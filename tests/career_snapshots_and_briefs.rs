//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]; no network or inference.
use cognitive_career::*;
use cognitive_contracts::ContractError;
use cognitive_controller::ControllerService;
use cognitive_memory::DurableStore;
use cognitive_policy::PolicyConfig;

fn profile() -> CandidateProfile {
    serde_json::from_str(include_str!("../fixtures/ats/candidate_profile.synthetic.json")).unwrap()
}
fn job(name: &str) -> JobPosting {
    let raw = match name {
        "greenhouse" => include_str!("../fixtures/ats/greenhouse_systems_rust.json"),
        "lever" => include_str!("../fixtures/ats/lever_distributed_runtime.json"),
        _ => include_str!("../fixtures/ats/ashby_security_sandbox.json"),
    };
    JobPosting::parse_json(raw).unwrap()
}
fn controller(root: &std::path::Path) -> ControllerService {
    ControllerService::open(&root.join("controller.db"), PolicyConfig::strict_local_slice(root.join("artifacts"), false)).unwrap()
}

#[test]
fn two_application_briefs_use_exact_retained_resume_and_offline_template() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut ctl = controller(temp.path());
    let mut p = profile();
    let pid = ctl.store_mut().save_candidate_profile(&p, 1).unwrap();
    let a = ctl.prepare_career_application(&pid, &job("greenhouse"), 2).unwrap();
    let b = ctl.prepare_career_application(&pid, &job("lever"), 3).unwrap();
    assert_ne!(a.snapshot.resume.content_sha256, b.snapshot.resume.content_sha256);
    assert_ne!(a.snapshot.snapshot_id, b.snapshot.snapshot_id);
    assert!(a.snapshot.resume.diff_vs_base[0].contains("no_reordering"));
    assert!(b.snapshot.resume.diff_vs_base[0].contains("reordered"));
    assert_eq!(ctl.prepare_career_application(&pid, &job("greenhouse"), 4).unwrap(), a);
    let ba = ctl.prepare_interview_brief(&a.snapshot.snapshot_id, 5).unwrap();
    let bb = ctl.prepare_interview_brief(&b.snapshot.snapshot_id, 6).unwrap();
    assert_eq!(ba.resume_sha256, a.snapshot.resume.content_sha256);
    assert_eq!(bb.resume_sha256, b.snapshot.resume.content_sha256);
    assert!(ba.preparation_questions.iter().any(|q| q.contains("Kubernetes")));
    assert!(bb.preparation_questions.iter().any(|q| q.contains("TLA+")));
    for (brief, snap) in [(&ba, &a.snapshot), (&bb, &b.snapshot)] {
        assert_eq!(brief.snapshot_id, snap.snapshot_id);
        assert_eq!(brief.rendering_mode, "template_inference_unavailable");
        assert!(brief.editable_markdown.contains(&snap.job.description));
        for line in &snap.resume.lines { assert!(brief.editable_markdown.contains(line)); }
        for ex in &brief.linked_examples {
            assert!(snap.resume.line_sources.contains(&format!("experience:{}", ex.experience_item_id)));
        }
        let raw = serde_json::to_string(snap).unwrap();
        assert!(!raw.contains("PRIVATE_DEMOGRAPHIC_SENTINEL"));
        assert!(!raw.contains("UNVERIFIED_EXPERIENCE_SENTINEL"));
        assert!(!brief.editable_markdown.contains("PRIVATE_DEMOGRAPHIC_SENTINEL"));
    }
    p.experience[0].summary = "Updated owner history".into();
    let new_pid = ctl.store_mut().save_candidate_profile(&p, 7).unwrap();
    assert_ne!(pid, new_pid);
    drop(ctl);
    let mut ctl = controller(temp.path());
    assert_eq!(ctl.store().application_snapshot(&a.snapshot.snapshot_id).unwrap(), a.snapshot);
    assert_eq!(ctl.prepare_interview_brief(&a.snapshot.snapshot_id, 8).unwrap(), ba);
    assert_eq!(ctl.store().interview_brief(&bb.brief_id).unwrap(), bb);
}

#[test]
fn invalid_followup_date_creates_no_inbox_row_and_valid_leap_day_replays() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut ctl = controller(temp.path());
    let pid = ctl.store_mut().save_candidate_profile(&profile(), 1).unwrap();
    let application = ctl.prepare_career_application(&pid, &job("lever"), 2).unwrap();
    let snapshot_id = &application.snapshot.snapshot_id;
    let timezone = "America/New_York";
    let error = ctl.store_mut().record_interview_followup(
        snapshot_id, None, "2044-06-31", timezone, 3,
    ).unwrap_err();
    assert!(matches!(error, ContractError::InvalidState(message) if message.contains("YYYY-MM-DD")));
    drop(ctl);

    let mut ctl = controller(temp.path());
    assert!(ctl.store().list_inbox_items().unwrap().is_empty());
    assert!(ctl.store().list_commitments(None, 20, 0).unwrap().is_empty());
    let valid = ctl.store_mut().record_interview_followup(
        snapshot_id, None, "2032-02-29", timezone, 4,
    ).unwrap();
    assert_eq!(valid.due_local_date.as_deref(), Some("2032-02-29"));
    assert_eq!(valid.due_at_ms, Some(1_961_676_000_000));
    assert_eq!(valid.scope, "career.inbox");
    drop(ctl);

    let mut ctl = controller(temp.path());
    let replay = ctl.store_mut().record_interview_followup(
        snapshot_id, None, "2032-02-29", timezone, 5,
    ).unwrap();
    assert_eq!(replay, valid);
    let inbox = ctl.store().list_inbox_items().unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].linked_commitment_id.as_ref(), Some(&valid.commitment_id));
    assert_eq!(ctl.store().list_commitments(None, 20, 0).unwrap(), vec![valid]);
}

#[test]
fn career_sources_delete_through_derivations_and_backup_replay_without_resurrection() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut ctl = controller(temp.path());
    let pid = ctl.store_mut().save_candidate_profile(&profile(), 1).unwrap();
    let a = ctl.prepare_career_application(&pid, &job("lever"), 2).unwrap();
    let brief = ctl.prepare_interview_brief(&a.snapshot.snapshot_id, 3).unwrap();
    let backup = temp.path().join("backup.db");
    ctl.store().backup_to_file(&backup).unwrap();
    let removed = ctl.store_mut().delete_memory_cascade(&pid, "owner_delete", 4).unwrap();
    assert_eq!(removed.len(), 3);
    assert!(ctl.store().candidate_profile(&pid).is_err());
    assert!(ctl.store().application_snapshot(&a.snapshot.snapshot_id).is_err());
    assert!(ctl.store().interview_brief(&brief.brief_id).is_err());
    assert!(ctl.store_mut().save_candidate_profile(&profile(), 5).is_err());
    assert!(ctl.store().search_memory_scoped("Synthetic", &["career.private"], true, 5, 20).unwrap().is_empty());
    let tombstones = ctl.store().export_tombstones().unwrap();
    let mut restored = DurableStore::open(&backup).unwrap();
    restored.apply_retained_tombstones(&tombstones, 6).unwrap();
    assert!(restored.application_snapshot(&a.snapshot.snapshot_id).is_err());
    assert!(restored.interview_brief(&brief.brief_id).is_err());
    assert!(restored.search_memory_scoped("Synthetic", &["career.private"], true, 7, 20).unwrap().is_empty());
}

#[test]
fn form_plans_fail_closed_for_sensitive_fields_captcha_and_unverified_skills() {
    let p = profile();
    for platform in ["greenhouse", "lever", "ashby"] {
        let j = job(platform);
        let r = build_tailored_resume(&j, &p);
        let plan = plan_form_fill(&j, &p, &r);
        assert!(!plan.ready_for_preview);
        assert!(!plan.paused_for_owner.is_empty());
        assert_eq!(r.excluded_unverified_items, ["unverified"]);
    }
    let mut j = job("lever");
    j.fields[4].sensitive = false; // Untrusted field metadata cannot downgrade legal answers.
    let plan = plan_form_fill(&j, &p, &build_tailored_resume(&j, &p));
    assert!(plan.paused_for_owner.iter().any(|f| f.field_id == "sponsorship_needed"));
    assert!(plan.skipped_optional.contains(&"veteran_status".to_string()));
    j.required_skills = vec!["".into(), "Ru".into(), "Rust compiler internals".into()];
    assert!(evaluate_fit(&j, &p).matched_skills.is_empty());
    j.mfa_required = true;
    let plan = plan_form_fill(&j, &p, &build_tailored_resume(&j, &p));
    assert!(plan.blocking_reasons.iter().any(|r| r.starts_with("mfa_required")));
}

#[test]
fn tampered_resume_snapshot_and_brief_are_rejected_and_pause_blocks_writes() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut ctl = controller(temp.path());
    let p = profile();
    let pid = ctl.store_mut().save_candidate_profile(&p, 1).unwrap();
    let j = job("lever");
    let mut resume = build_tailored_resume(&j, &p);
    resume.lines.push("Fabricated qualification".into());
    assert!(ApplicationSnapshot::freeze(&j, &p, &resume).is_err());
    let mut a = ctl.prepare_career_application(&pid, &j, 2).unwrap();
    a.snapshot.experience_used[0].summary = "Fabricated".into();
    assert!(ctl.store_mut().save_application_snapshot(&pid, &a.snapshot, 3).is_err());
    let mut brief = ctl.prepare_interview_brief(&a.snapshot.snapshot_id, 4).unwrap();
    brief.editable_markdown.push_str("fabricated evidence");
    assert!(ctl.store_mut().save_interview_brief(&brief, 5).is_err());
    ctl.set_global_pause(true, Some("test"), 6).unwrap();
    assert!(matches!(ctl.prepare_career_application(&pid, &j, 7), Err(ContractError::GlobalPauseActive { .. })));
    assert!(matches!(ctl.prepare_interview_brief(&a.snapshot.snapshot_id, 7), Err(ContractError::GlobalPauseActive { .. })));
}

#[test]
fn profile_and_job_schemas_reject_unknown_fields_and_duplicate_provenance() {
    let mut raw = serde_json::to_value(profile()).unwrap();
    raw["grant_permissions"] = true.into();
    assert!(serde_json::from_value::<CandidateProfile>(raw).is_err());
    let mut raw = serde_json::to_value(job("lever")).unwrap();
    raw["execute_shell"] = "ignored".into();
    assert!(JobPosting::parse_json(&raw.to_string()).is_err());
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut ctl = controller(temp.path());
    let mut p = profile();
    p.facts.push(p.facts[0].clone());
    assert!(ctl.store_mut().save_candidate_profile(&p, 1).is_err());
}

#[test]
fn mock_lever_receipt_requires_a_fresh_approval() {
    use cognitive_career::mock_ats::State;
    use cognitive_memory::career_ops::MockDecision;
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let mut ctl = controller(temp.path());
    let pid = ctl.store_mut().save_candidate_profile(&profile(), 1).unwrap();
    let app = ctl.prepare_career_application(&pid, &job("lever"), 2).unwrap();
    let store = ctl.store_mut();
    let draft = store.start_mock_application(&pid, &app.snapshot.snapshot_id, 3).unwrap();
    let answers = [("sponsorship_needed".into(), "no".into())].into();
    let (ready, _) = store.decide_mock_application(
        &draft.id, 1, MockDecision::Revise(&answers), 4,
    ).unwrap();
    let approve = || MockDecision::Approve(&ready.preview_sha256);
    store.decide_mock_application(&draft.id, 2, approve(), 5).unwrap();
    let expiry = 900_005;
    assert!(store.decide_mock_application(
        &draft.id, 3, MockDecision::Submit { lose_receipt: false }, expiry,
    ).is_err());
    assert!(store.build_needs_review_view(expiry).unwrap().items.iter()
        .any(|item| item.review_id == draft.id));
    store.decide_mock_application(&draft.id, 3, approve(), expiry).unwrap();
    let (confirmed, receipt) = store.decide_mock_application(
        &draft.id, 4, MockDecision::Submit { lose_receipt: false }, expiry + 1,
    ).unwrap();
    assert_eq!(confirmed.state, State::SubmittedConfirmed);
    assert_eq!(receipt.unwrap().preview_sha256, ready.preview_sha256);
}
