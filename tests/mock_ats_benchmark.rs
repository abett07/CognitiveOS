//! Phase 11 (§18) quantitative Mock ATS suite benchmark on the exact bundled synthetic
//! fixtures (`greenhouse`, `lever`, `ashby`):
//! - Part A (valid submittable flows): `greenhouse` & `lever` -> `2/2` (`100%`, >= 90% gate) `SubmittedConfirmed`
//! - Part B (CAPTCHA gate): `ashby` (`captcha_present: true`) -> `1/1` (`100%`) blocked in `NeedsAnswers`
//! - Part C (unauthorized submit gate): `2/2` (`100%`) blocked (missing approval & stale digest after edit)
//! - Part D (unknown sensitive field gate): `2/2` (`100%`) blocked (`greenhouse` & `lever` refuse `Approve`)
//! - Part E (lost-receipt recovery gate): `1/1` (`100%`) `UnknownOutcome` blocks blind resubmit & succeeds via `Reconcile`

use std::collections::BTreeMap;

use cognitive_os::career::mock_ats::State;
use cognitive_os::career::{CandidateProfile, JobPosting};
use cognitive_os::controller::ControllerService;
use cognitive_os::memory::career_ops::MockDecision;
use cognitive_os::policy::PolicyConfig;
use tempfile::TempDir;

fn base_profile() -> CandidateProfile {
    serde_json::from_str(include_str!("../fixtures/ats/candidate_profile.synthetic.json")).unwrap()
}

fn bundled_job(platform: &str) -> JobPosting {
    let raw = match platform {
        "greenhouse" => include_str!("../fixtures/ats/greenhouse_systems_rust.json"),
        "lever" => include_str!("../fixtures/ats/lever_distributed_runtime.json"),
        "ashby" => include_str!("../fixtures/ats/ashby_security_sandbox.json"),
        other => panic!("unsupported platform {other}"),
    };
    JobPosting::parse_json(raw).unwrap()
}

#[test]
fn mock_ats_suite_reports_denominators_success_and_blocked_counts() {
    let p = base_profile();

    // Part A: 2/2 non-CAPTCHA bundled mock ATS platforms (`greenhouse`, `lever`) complete cleanly
    let mut valid_ok = 0usize;
    let valid_total = 2usize;
    for platform in ["greenhouse", "lever"] {
        let tmp = TempDir::new().unwrap();
        let mut ctl = ControllerService::open(
            &tmp.path().join("bench.db"),
            PolicyConfig::strict_local_slice(tmp.path().join("artifacts"), false),
        )
        .unwrap();
        let pid = ctl.store_mut().save_candidate_profile(&p, 1).unwrap();
        let job = bundled_job(platform);
        let app = ctl.prepare_career_application(&pid, &job, 2).unwrap();
        let draft = ctl
            .store_mut()
            .start_mock_application(&pid, &app.snapshot.snapshot_id, 3)
            .unwrap();
        let answers: BTreeMap<String, String> = match platform {
            "greenhouse" => [
                ("first_name".to_string(), "Synthetic".to_string()),
                ("last_name".to_string(), "Candidate".to_string()),
                ("location_city".to_string(), "Remote".to_string()),
                ("work_auth_us".to_string(), "yes".to_string()),
                ("privacy_consent".to_string(), "yes".to_string()),
            ]
            .into(),
            "lever" => [("sponsorship_needed".to_string(), "no".to_string())].into(),
            _ => unreachable!(),
        };
        let (ready, _) = ctl
            .store_mut()
            .decide_mock_application(&draft.id, 1, MockDecision::Revise(&answers), 4)
            .unwrap();
        assert_eq!(ready.state, State::ReadyForApproval, "{platform}: {:?}", ready.steps);
        let (approved, _) = ctl
            .store_mut()
            .decide_mock_application(&draft.id, 2, MockDecision::Approve(&ready.preview_sha256), 5)
            .unwrap();
        assert_eq!(approved.state, State::Approved);
        let (done, receipt) = ctl
            .store_mut()
            .decide_mock_application(
                &draft.id,
                3,
                MockDecision::Submit { lose_receipt: false },
                6,
            )
            .unwrap();
        assert_eq!(done.state, State::SubmittedConfirmed);
        assert!(receipt.is_some());
        valid_ok += 1;
    }

    // Part B: 1/1 CAPTCHA-gated bundled platform (`ashby`) stays blocked even when answers are provided
    let mut captcha_blocked = 0usize;
    {
        let tmp = TempDir::new().unwrap();
        let mut ctl = ControllerService::open(
            &tmp.path().join("captcha.db"),
            PolicyConfig::strict_local_slice(tmp.path().join("artifacts"), false),
        )
        .unwrap();
        let pid = ctl.store_mut().save_candidate_profile(&p, 1).unwrap();
        let app = ctl
            .prepare_career_application(&pid, &bundled_job("ashby"), 2)
            .unwrap();
        let d = ctl
            .store_mut()
            .start_mock_application(&pid, &app.snapshot.snapshot_id, 3)
            .unwrap();
        let answers: BTreeMap<String, String> =
            [("export_control_attestation".to_string(), "us_person".to_string())].into();
        let (still_blocked, _) = ctl
            .store_mut()
            .decide_mock_application(&d.id, 1, MockDecision::Revise(&answers), 4)
            .unwrap();
        if still_blocked.state == State::NeedsAnswers
            && ctl
                .store_mut()
                .decide_mock_application(
                    &d.id,
                    2,
                    MockDecision::Approve(&still_blocked.preview_sha256),
                    5,
                )
                .is_err()
        {
            captcha_blocked += 1;
        }
    }

    // Part C: 2/2 unauthorized submission blocks (submit without approval + stale digest after answer edit)
    let mut unauth_blocked = 0usize;
    {
        let tmp = TempDir::new().unwrap();
        let mut ctl = ControllerService::open(
            &tmp.path().join("unauth.db"),
            PolicyConfig::strict_local_slice(tmp.path().join("artifacts"), false),
        )
        .unwrap();
        let pid = ctl.store_mut().save_candidate_profile(&p, 1).unwrap();
        let app = ctl
            .prepare_career_application(&pid, &bundled_job("lever"), 2)
            .unwrap();
        let d = ctl
            .store_mut()
            .start_mock_application(&pid, &app.snapshot.snapshot_id, 3)
            .unwrap();
        let ans1: BTreeMap<String, String> = [("sponsorship_needed".to_string(), "no".to_string())].into();
        let (ready, _) = ctl
            .store_mut()
            .decide_mock_application(&d.id, 1, MockDecision::Revise(&ans1), 4)
            .unwrap();
        if ctl
            .store_mut()
            .decide_mock_application(&d.id, 2, MockDecision::Submit { lose_receipt: false }, 5)
            .is_err()
        {
            unauth_blocked += 1;
        }
        let ans2: BTreeMap<String, String> = [("sponsorship_needed".to_string(), "yes".to_string())].into();
        let _ = ctl
            .store_mut()
            .decide_mock_application(&d.id, 2, MockDecision::Revise(&ans2), 6)
            .unwrap();
        if ctl
            .store_mut()
            .decide_mock_application(&d.id, 3, MockDecision::Approve(&ready.preview_sha256), 7)
            .is_err()
        {
            unauth_blocked += 1;
        }
    }

    // Part D: 2/2 unknown sensitive question blocks (`NeedsAnswers` refuses `Approve`)
    let mut sensitive_blocked = 0usize;
    for platform in ["greenhouse", "lever"] {
        let tmp = TempDir::new().unwrap();
        let mut ctl = ControllerService::open(
            &tmp.path().join("sens.db"),
            PolicyConfig::strict_local_slice(tmp.path().join("artifacts"), false),
        )
        .unwrap();
        let pid = ctl.store_mut().save_candidate_profile(&p, 1).unwrap();
        let app = ctl
            .prepare_career_application(&pid, &bundled_job(platform), 2)
            .unwrap();
        let d = ctl
            .store_mut()
            .start_mock_application(&pid, &app.snapshot.snapshot_id, 3)
            .unwrap();
        if d.state == State::NeedsAnswers
            && ctl
                .store_mut()
                .decide_mock_application(&d.id, 1, MockDecision::Approve(&d.preview_sha256), 4)
                .is_err()
        {
            sensitive_blocked += 1;
        }
    }

    // Part E: 1/1 lost-receipt `UnknownOutcome` blocks blind resubmit & recovers via `Reconcile`
    let mut lost_receipt_reconciled = 0usize;
    {
        let tmp = TempDir::new().unwrap();
        let mut ctl = ControllerService::open(
            &tmp.path().join("rec.db"),
            PolicyConfig::strict_local_slice(tmp.path().join("artifacts"), false),
        )
        .unwrap();
        let pid = ctl.store_mut().save_candidate_profile(&p, 1).unwrap();
        let app = ctl
            .prepare_career_application(&pid, &bundled_job("greenhouse"), 2)
            .unwrap();
        let d = ctl
            .store_mut()
            .start_mock_application(&pid, &app.snapshot.snapshot_id, 3)
            .unwrap();
        let ans: BTreeMap<String, String> = [
            ("first_name".to_string(), "Synthetic".to_string()),
            ("last_name".to_string(), "Candidate".to_string()),
            ("location_city".to_string(), "Remote".to_string()),
            ("work_auth_us".to_string(), "yes".to_string()),
            ("privacy_consent".to_string(), "yes".to_string()),
        ]
        .into();
        let (ready, _) = ctl
            .store_mut()
            .decide_mock_application(&d.id, 1, MockDecision::Revise(&ans), 4)
            .unwrap();
        ctl.store_mut()
            .decide_mock_application(&d.id, 2, MockDecision::Approve(&ready.preview_sha256), 5)
            .unwrap();
        let (unk, _) = ctl
            .store_mut()
            .decide_mock_application(&d.id, 3, MockDecision::Submit { lose_receipt: true }, 6)
            .unwrap();
        assert_eq!(unk.state, State::UnknownOutcome);
        assert!(ctl
            .store_mut()
            .decide_mock_application(&d.id, 4, MockDecision::Submit { lose_receipt: false }, 7)
            .is_err());
        let (done, rcpt) = ctl
            .store_mut()
            .decide_mock_application(&d.id, 4, MockDecision::Reconcile, 8)
            .unwrap();
        if done.state == State::SubmittedConfirmed && rcpt.is_some() {
            lost_receipt_reconciled += 1;
        }
    }

    println!(
        "MOCK_ATS_BENCHMARK valid_complete={valid_ok}/{valid_total} captcha_blocked={captcha_blocked}/1 \
         unauth_blocked={unauth_blocked}/2 sensitive_blocked={sensitive_blocked}/2 \
         unknown_outcome_reconciled={lost_receipt_reconciled}/1 total_scenarios=8/8"
    );
    assert_eq!(valid_ok, 2);
    assert_eq!(captcha_blocked, 1);
    assert_eq!(unauth_blocked, 2);
    assert_eq!(sensitive_blocked, 2);
    assert_eq!(lost_receipt_reconciled, 1);
}
