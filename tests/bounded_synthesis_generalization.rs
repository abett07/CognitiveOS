//! Bounded novel skill synthesis + real generalization (Mandate B Phases 3-4).
//!
//! Task: normalize a previously unavailable expense-table transformation
//! (mixed date formats, currency forms, column orders, duplicates, invalid
//! rows, missing optional values, Unicode) and generate a spreadsheet via
//! the existing verified `build_typed_xlsx_from_rows` / DEF-004 path.
//!
//! The builtin `table_to_xlsx/v1` recipe only extracts a pipe/CSV table and
//! encodes it; it cannot normalize dates, currencies, categories, dedupe,
//! or reorder by header name. The test first proves that gap (every single
//! existing operation is refuted on the train set), then synthesizes a
//! bounded composition, then evaluates it on protected holdout datasets the
//! search never saw. Holdout authorship is independent of the search: the
//! holdout tables live in this file, the search function receives only the
//! train examples, and the evaluator inputs are cloned and compared
//! afterwards so no candidate can modify its evaluator.
//!
//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]
//! No LLM inference is involved anywhere in this file: the synthesis engine
//! is a pure function in `cognitive-cognition`, which has no inference
//! dependency, and the promoted program runs as data through
//! `apply_program`. Token use is therefore exactly 0.

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use cognitive_cognition::bounded_synthesis::{
    apply_program, record_model_proposal, synthesize, try_activate_model_proposal,
    verify_holdout, Example, Program, SynthesisKind, SynthesisReport, SynthesisRequest,
    Table, TransformOp,
};
use cognitive_cognition::skill_acquisition::{
    scan_untrusted_research_content, CandidateAssessment, SkillAcquisitionRegistry,
    SkillLifecycleState,
};
use cognitive_tools::asda_vertical_slice::{
    build_typed_xlsx_from_rows, verify_xlsx_with_def004,
};

fn table(rows: &[&[&str]]) -> Table {
    rows.iter()
        .map(|r| r.iter().map(|c| c.to_string()).collect())
        .collect()
}

fn category_mapping() -> Vec<(String, String)> {
    vec![
        ("books".into(), "books".into()),
        ("food".into(), "food".into()),
        ("groceries".into(), "food".into()),
        ("transport".into(), "transport".into()),
        ("uncategorized".into(), "uncategorized".into()),
    ]
}

/// Grounded op library for the expense-normalization task: operations
/// already parameterized with this task's column names and mappings.
/// The search composes them; it never invents new parameters.
fn grounded_ops() -> Vec<TransformOp> {
    vec![
        TransformOp::TrimCells,
        TransformOp::SelectColumns {
            headers: vec![
                "date".into(),
                "merchant".into(),
                "amount".into(),
                "category".into(),
            ],
        },
        TransformOp::NormalizeDate {
            column: "date".into(),
        },
        TransformOp::NormalizeCurrency {
            column: "amount".into(),
        },
        TransformOp::FillMissing {
            column: "category".into(),
            value: "uncategorized".into(),
        },
        TransformOp::NormalizeCategory {
            column: "category".into(),
            mapping: category_mapping(),
        },
        TransformOp::Deduplicate {
            key_columns: vec![
                "date".into(),
                "merchant".into(),
                "amount".into(),
                "category".into(),
            ],
        },
        TransformOp::DropEmptyRows,
    ]
}

fn train_examples() -> Vec<Example> {
    vec![
        Example {
            input: table(&[
                &["merchant", "date", "amount", "category"],
                &["  Acme Books ", "2026-01-05", "$12.50", "Books"],
                &["Café Luna", "15/02/2026", "42", "FOOD"],
                &["Bücher GmbH", "5 Jan 2026", "$1,234.56", "books"],
                &["Acme Books", "2026-01-05", "$12.50", "Books"],
                &["Bad Row", "not-a-date", "$3.00", "food"],
                &["NoCat Shop", "2026-03-01", "7.5", ""],
            ]),
            expected: table(&[
                &["date", "merchant", "amount", "category"],
                &["2026-01-05", "Acme Books", "12.50", "books"],
                &["2026-02-15", "Café Luna", "42.00", "food"],
                &["2026-01-05", "Bücher GmbH", "1234.56", "books"],
                &["2026-03-01", "NoCat Shop", "7.50", "uncategorized"],
            ]),
        },
        Example {
            input: table(&[
                &["amount", "category", "date", "merchant"],
                &["€9.99", "groceries", "2026/03/04", "Market €uro"],
                &["100", "transport", "12 Mar 2026", "Taxi Ångström"],
                &["abc", "food", "2026-01-02", "Bad Amount"],
                &["€9.99", "groceries", "2026/03/04", "Market €uro"],
            ]),
            expected: table(&[
                &["date", "merchant", "amount", "category"],
                &["2026-03-04", "Market €uro", "9.99", "food"],
                &["2026-03-12", "Taxi Ångström", "100.00", "transport"],
            ]),
        },
    ]
}

/// Protected holdout datasets. The search never receives these.
/// H1 column order, H2 date formats, H3 missing optionals + Unicode,
/// H4 duplicates, H5 unexpected types + invalid rows, H6 ambiguous dates
/// (must abstain, never guess).
fn holdout_examples() -> Vec<Example> {
    vec![
        Example {
            // H1: different column order, clean ISO dates.
            input: table(&[
                &["category", "amount", "merchant", "date"],
                &["food", "3.50", "Tea House", "2026-05-01"],
                &["transport", "20", "Taxi Ångström", "2026-05-02"],
            ]),
            expected: table(&[
                &["date", "merchant", "amount", "category"],
                &["2026-05-01", "Tea House", "3.50", "food"],
                &["2026-05-02", "Taxi Ångström", "20.00", "transport"],
            ]),
        },
        Example {
            // H2: alternative date formats.
            input: table(&[
                &["date", "merchant", "amount", "category"],
                &["12 Mar 2026", "March Shop", "$5.00", "books"],
                &["2026/04/01", "April Store", "10", "food"],
                &["28/02/2026", "Feb End", "€2.25", "groceries"],
            ]),
            expected: table(&[
                &["date", "merchant", "amount", "category"],
                &["2026-03-12", "March Shop", "5.00", "books"],
                &["2026-04-01", "April Store", "10.00", "food"],
                &["2026-02-28", "Feb End", "2.25", "food"],
            ]),
        },
        Example {
            // H3: missing optional values + Unicode round-trip.
            input: table(&[
                &["merchant", "amount", "date", "category"],
                &["Café Münchner ☕ 日本語", "", "2026-06-10", ""],
                &["Ünïcode Books", "$0.99", "2026-06-11", "Books"],
            ]),
            expected: table(&[
                &["date", "merchant", "amount", "category"],
                &["2026-06-10", "Café Münchner ☕ 日本語", "", "uncategorized"],
                &["2026-06-11", "Ünïcode Books", "0.99", "books"],
            ]),
        },
        Example {
            // H4: duplicate records collapse to one.
            input: table(&[
                &["date", "merchant", "amount", "category"],
                &["2026-07-01", "Dup Store", "5.00", "food"],
                &["2026-07-01", "Dup Store", "5.00", "food"],
                &["2026-07-01", "Dup Store", "5.00", "food"],
                &["2026-07-02", "Solo", "6.00", "books"],
            ]),
            expected: table(&[
                &["date", "merchant", "amount", "category"],
                &["2026-07-01", "Dup Store", "5.00", "food"],
                &["2026-07-02", "Solo", "6.00", "books"],
            ]),
        },
        Example {
            // H5: unexpected input types + invalid rows (dropped, 2/5 < 50%).
            input: table(&[
                &["merchant", "date", "amount", "category"],
                &["Int Amount", "2026-08-01", "42", "food"],
                &["Float Amount", "2026-08-02", "7.5", "GROCERIES"],
                &["Bad Date", "2026-13-40", "1.00", "food"],
                &["Bad Amount", "2026-08-03", "abc", "food"],
                &["  Spaced  ", "2026-08-04", "  $9.00  ", "books"],
            ]),
            expected: table(&[
                &["date", "merchant", "amount", "category"],
                &["2026-08-01", "Int Amount", "42.00", "food"],
                &["2026-08-02", "Float Amount", "7.50", "food"],
                &["2026-08-04", "Spaced", "9.00", "books"],
            ]),
        },
        Example {
            // H6: ambiguous slash dates must abstain, never guess.
            // `expected` is a placeholder: abstention means it is never
            // compared; verify_holdout records the abstention explicitly.
            input: table(&[
                &["date", "merchant", "amount", "category"],
                &["05/06/2026", "Amb One", "1.00", "food"],
                &["06/07/2026", "Amb Two", "2.00", "books"],
            ]),
            expected: table(&[
                &["date", "merchant", "amount", "category"],
                &["05/06/2026", "Amb One", "1.00", "food"],
                &["06/07/2026", "Amb Two", "2.00", "books"],
            ]),
        },
    ]
}

fn run_synthesis() -> SynthesisReport {
    let train = train_examples();
    let before = serde_json::to_string(&train).expect("train serializes");
    let report = synthesize(SynthesisRequest {
        train: train.clone(),
        grounded_ops: grounded_ops(),
        max_depth: 8,
        beam_width: 48,
        max_candidates: 16_384,
    })
    .expect("bounded synthesis finds a program");
    // Evaluator isolation: no candidate could modify the train examples.
    assert_eq!(
        serde_json::to_string(&train).expect("train serializes"),
        before,
        "synthesis must not mutate its evaluator inputs"
    );
    report
}

/// Peak resident set size (KiB) from /proc/self/status, Linux-only.
fn peak_rss_kib() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            return rest.trim().split_whitespace().next()?.parse().ok();
        }
    }
    None
}

fn evidence_path(name: &str) -> PathBuf {
    if let Ok(dir) = std::env::var("COGNITIVEOS_EVIDENCE_DIR") {
        PathBuf::from(dir).join(name)
    } else {
        PathBuf::from("var/audit-evolution").join(name)
    }
}

#[test]
fn no_single_existing_operation_satisfies_the_task() {
    // Gap proof: every grounded single op is refuted on the train set,
    // and the identity (predefined-recipe) case does not apply.
    let train = train_examples();
    assert!(
        train.iter().any(|ex| ex.input != ex.expected),
        "task must need a transformation (identity is not the answer)"
    );
    let mut refuted = 0;
    for op in grounded_ops() {
        let program = Program {
            ops: vec![op.clone()],
        };
        let passes = train.iter().all(|ex| {
            apply_program(&program, &ex.input)
                .map(|o| o.table == ex.expected)
                .unwrap_or(false)
        });
        assert!(!passes, "single op {op:?} must not satisfy the task");
        refuted += 1;
    }
    assert_eq!(refuted, grounded_ops().len());
}

#[test]
fn synthesis_finds_a_genuinely_new_procedure() {
    let rss_before = peak_rss_kib();
    let report = run_synthesis();
    let rss_after = peak_rss_kib();
    // Genuine synthesis, not discovery: all single ops were refuted and
    // the search needed counterexample-guided refinement.
    assert_eq!(report.kind, SynthesisKind::Synthesized);
    assert_eq!(report.single_op_refutations as usize, grounded_ops().len());
    assert!(
        !report.composition_refutations.is_empty(),
        "synthesis must show at least one refuted composition candidate (CEGIS)"
    );
    assert_eq!(report.train_passed, report.train_examples);
    assert_eq!(report.train_examples, 2);
    assert!(
        (report.program.ops.len() as u64) >= 2 && report.program.ops.len() <= 8,
        "program must be a bounded composition, got {} ops",
        report.program.ops.len()
    );
    // Digest is stable and binds the exact program.
    let digest = report.program.digest().expect("program digest");
    assert_eq!(digest, report.program_digest);
    assert_eq!(digest.len(), 64);
    let evidence = serde_json::json!({
        "phase": "bounded_novel_skill_synthesis",
        "environment": "Host: Ubuntu 26.04.1 Workstation [Fixture: Synthetic]",
        "kind": "synthesized",
        "program_digest_sha256": digest,
        "program_ops": serde_json::to_value(&report.program.ops).expect("ops serialize"),
        "candidates_evaluated": report.candidates_evaluated,
        "expansions_attempted": report.expansions_attempted,
        "single_op_refutations": report.single_op_refutations,
        "composition_refutations": report.composition_refutations,
        "elapsed_ms": report.elapsed_ms,
        "train_examples": report.train_examples,
        "train_passed": report.train_passed,
        "max_depth": report.max_depth,
        "llm_tokens_used": 0,
        "llm_calls": 0,
        "peak_rss_kib_before": rss_before,
        "peak_rss_kib_after": rss_after,
    });
    let path = evidence_path("bounded-synthesis-2026-12-09.json");
    fs::create_dir_all(path.parent().expect("evidence parent")).expect("evidence dir");
    fs::write(&path, serde_json::to_string_pretty(&evidence).expect("evidence json"))
        .expect("write synthesis evidence");
    println!("synthesis evidence: {}", path.display());
    println!(
        "synthesis: kind=synthesized candidates={} expansions={} refutations={} elapsed_ms={} ops={} digest={}",
        report.candidates_evaluated,
        report.expansions_attempted,
        report.composition_refutations.len(),
        report.elapsed_ms,
        report.program.ops.len(),
        digest
    );
}

#[test]
fn generalization_holdouts_pass_or_abstain_explicitly() {
    let report = run_synthesis();
    let holdout = holdout_examples();
    let started = Instant::now();
    let result = verify_holdout(&report.program, &holdout).expect("holdout eval");
    let total_us: u64 = result.latencies_us.iter().sum();
    // H1-H5 pass exactly; H6 abstains explicitly; nothing fails silently.
    assert_eq!(result.total, 6);
    assert_eq!(result.passed, 5, "failures: {:?}", result.failures);
    assert_eq!(result.failed, 0, "failures: {:?}", result.failures);
    assert_eq!(result.abstained, 1, "failures: {:?}", result.failures);
    assert_eq!(result.program_digest, report.program_digest);
    let evidence = serde_json::json!({
        "phase": "real_generalization",
        "environment": "Host: Ubuntu 26.04.1 Workstation [Fixture: Synthetic]",
        "program_digest_sha256": result.program_digest,
        "holdout_total": result.total,
        "holdout_passed": result.passed,
        "holdout_failed": result.failed,
        "holdout_abstained": result.abstained,
        "holdout_latencies_us": result.latencies_us,
        "holdout_total_us": total_us,
        "holdout_wall_ms": started.elapsed().as_millis(),
        "abstentions": result.failures,
        "synthesis": {
            "kind": "synthesized",
            "candidates_evaluated": report.candidates_evaluated,
            "expansions_attempted": report.expansions_attempted,
            "composition_refutations": report.composition_refutations.len(),
            "elapsed_ms": report.elapsed_ms,
        },
        "llm_tokens_used": 0,
        "llm_calls": 0,
    });
    let path = evidence_path("bounded-generalization-2026-12-09.json");
    fs::create_dir_all(path.parent().expect("evidence parent")).expect("evidence dir");
    fs::write(&path, serde_json::to_string_pretty(&evidence).expect("evidence json"))
        .expect("write generalization evidence");
    println!("generalization evidence: {}", path.display());
    println!(
        "generalization: passed={}/{} failed={} abstained={} total_holdout_us={}",
        result.passed, result.total, result.failed, result.abstained, total_us
    );
}

#[test]
fn promoted_program_runs_with_llm_disabled_and_activates_by_exact_digest() {
    let report = run_synthesis();
    let holdout = holdout_examples();
    // Authorized promotion through the real ASDA registry path:
    // quarantine -> independent holdout verification -> exact-digest
    // activation. The candidate is data; the program digest binds it.
    let program_json = serde_json::to_string(&report.program).expect("program json");
    let scan = scan_untrusted_research_content(&program_json);
    assert!(!scan.prompt_injection_detected);
    assert!(!scan.dangerous_shell_detected);
    let mut registry = SkillAcquisitionRegistry::new();
    let candidate = CandidateAssessment {
        candidate_id: "synth-expense-normalizer-v1".into(),
        capability_name: "expense_table_normalize_to_xlsx".into(),
        version: "synth-v1".into(),
        origin: "bounded_synthesis".into(),
        source_url: String::new(),
        requires_llm_at_runtime: false,
        arm64_compatible: true,
        x86_64_compatible: true,
        license: "Apache-2.0".into(),
        declared_permissions: vec!["notes.local".into()],
        untrusted_scan: scan,
        independent_eval_passed: false,
        artifact_digest_sha256: report.program_digest.clone(),
        artifact_content_json: None,
        state: SkillLifecycleState::Quarantined,
        rejection_reason: None,
    };
    let id = registry
        .quarantine_candidate(candidate)
        .expect("quarantine synthesized candidate");
    // Independent verification = the protected holdout evaluation.
    let result = verify_holdout(&report.program, &holdout).expect("holdout eval");
    let holdout_ok = result.failed == 0 && result.abstained == 1 && result.passed == 5;
    registry
        .record_independent_verification(&id, holdout_ok, "protected holdout 5 pass + 1 explicit abstention")
        .expect("record independent verification");
    assert!(holdout_ok);
    // Wrong digest and global pause both deny activation; the working
    // state is untouched on denial.
    assert!(registry
        .authorize_and_activate(&id, "0".repeat(64).as_str(), false)
        .is_err());
    assert!(registry
        .authorize_and_activate(&id, &report.program_digest, true)
        .is_err());
    let activated = registry
        .authorize_and_activate(&id, &report.program_digest, false)
        .expect("activate by exact digest");
    assert_eq!(activated, id);
    assert!(registry
        .active_skill("expense_table_normalize_to_xlsx")
        .is_some_and(|c| !c.requires_llm_at_runtime));

    // Re-run with ALL LLM inference disabled: the promoted program is a
    // pure data program executed by `apply_program` with no inference
    // backend in scope (cognitive-cognition has no inference dependency).
    // Zero LLM calls and zero tokens by construction.
    let rerun = verify_holdout(&report.program, &holdout).expect("no-llm rerun");
    assert_eq!(rerun.passed, 5);
    assert_eq!(rerun.failed, 0);
    assert_eq!(rerun.abstained, 1);
    assert_eq!(rerun.program_digest, report.program_digest);
    println!(
        "promotion: candidate={id} active digest={} no-llm rerun passed={}/{} abstained={} llm_calls=0 llm_tokens=0",
        report.program_digest, rerun.passed, rerun.total, rerun.abstained
    );
}

#[test]
fn synthesized_output_generates_a_verified_xlsx_artifact() {
    let report = run_synthesis();
    // H3 (Unicode + missing optionals) through the existing verified
    // artifact path: typed XLSX build + independent DEF-004 verification.
    let holdout = holdout_examples();
    let h3 = &holdout[2];
    let outcome = apply_program(&report.program, &h3.input).expect("apply to H3");
    assert_eq!(outcome.table, h3.expected);
    let xlsx = build_typed_xlsx_from_rows(
        "expenses",
        "synthesis-holdout-h3",
        &outcome.table,
    )
    .expect("build typed xlsx from synthesized output");
    let verified = verify_xlsx_with_def004(
        &xlsx,
        &[
            "Café Münchner ☕ 日本語",
            "2026-06-10",
            "uncategorized",
            "0.99",
        ],
    )
    .expect("DEF-004 verifies synthesized workbook");
    assert_eq!(verified.byte_len, xlsx.len());
    assert!(verified.recovered_cell_count >= 8);
    println!(
        "xlsx artifact: sha256={} bytes={} recovered_cells={}",
        verified.xlsx_sha256, verified.byte_len, verified.recovered_cell_count
    );
}

#[test]
fn outcome_kinds_are_recorded_separately() {
    // (1) Existing capability discovery: one op suffices.
    let single = synthesize(SynthesisRequest {
        train: vec![Example {
            input: table(&[&["a", "b"], &[" x ", "y"]]),
            expected: table(&[&["a", "b"], &["x", "y"]]),
        }],
        grounded_ops: vec![TransformOp::TrimCells, TransformOp::DropEmptyRows],
        max_depth: 4,
        beam_width: 8,
        max_candidates: 256,
    })
    .expect("single-op synthesis");
    assert_eq!(single.kind, SynthesisKind::ExistingCapability);

    // (2) Predefined-recipe acquisition: identity is the builtin route.
    let identity = synthesize(SynthesisRequest {
        train: vec![Example {
            input: table(&[&["a", "b"], &["1", "2"]]),
            expected: table(&[&["a", "b"], &["1", "2"]]),
        }],
        grounded_ops: vec![TransformOp::TrimCells],
        max_depth: 4,
        beam_width: 8,
        max_candidates: 256,
    })
    .expect("identity synthesis");
    assert_eq!(identity.kind, SynthesisKind::PredefinedRecipe);
    assert!(identity.program.ops.is_empty());

    // (3) Composition of existing verified skills: a two-op program that
    // is the first composition candidate tried (zero refuted composition
    // candidates). Neither single op yields the expected headers, so no
    // composition refutation is logged before the winner is found.
    let composed = synthesize(SynthesisRequest {
        train: vec![Example {
            input: table(&[&["x", "y"], &[" 1 ", " 2 "]]),
            expected: table(&[&["a", "b"], &[" 2 ", " 1 "]]),
        }],
        grounded_ops: vec![
            TransformOp::SelectColumns {
                headers: vec!["y".into(), "x".into()],
            },
            TransformOp::RenameHeaders {
                mapping: vec![("y".into(), "a".into()), ("x".into(), "b".into())],
            },
        ],
        max_depth: 4,
        beam_width: 8,
        max_candidates: 256,
    })
    .expect("composition synthesis");
    assert_eq!(composed.kind, SynthesisKind::Composition);
    assert!(composed.composition_refutations.is_empty());

    // (4) Model-generated proposal without executable qualification:
    // recorded only, activation always denied. This is NOT a discovery.
    let proposal = record_model_proposal(
        "{\"ops\":[{\"TrimCells\":null}]} // model-suggested, untested",
    );
    assert_eq!(proposal.kind, SynthesisKind::ModelProposalUnqualified);
    assert!(!proposal.qualified);
    assert!(try_activate_model_proposal(&proposal).is_err());
}
