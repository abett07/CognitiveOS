//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic], separate CLI processes.
use std::process::Command;

#[test]
fn owner_cli_prepares_retained_application_brief_and_deletes_sources() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = tempfile::tempdir_in(&repo).unwrap();
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_cogctl"))
            .args(["--database", temp.path().join("controller.db").to_str().unwrap(),
                "--sandbox-root", temp.path().join("artifacts").to_str().unwrap()])
            .args(args).current_dir(&repo).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let imported = run(&["career-profile-import", "--file", "fixtures/ats/candidate_profile.synthetic.json"]);
    let profile_id = imported["profile_id"].as_str().unwrap();
    let application = run(&["career-prepare", "--profile-id", profile_id, "--job", "fixtures/ats/lever_distributed_runtime.json"]);
    let snapshot_id = application["snapshot"]["snapshot_id"].as_str().unwrap();
    assert_eq!(application["snapshot"]["submission_state"], "prepared_not_submitted");
    let brief = run(&["interview-brief", "--snapshot-id", snapshot_id]);
    assert_eq!(brief["snapshot_id"], snapshot_id);
    assert_eq!(brief["resume_sha256"], application["snapshot"]["resume"]["content_sha256"]);
    assert_eq!(brief["rendering_mode"], "template_inference_unavailable");
    assert!(!brief.to_string().contains("PRIVATE_DEMOGRAPHIC_SENTINEL"));
    assert_eq!(run(&["interview-brief", "--snapshot-id", snapshot_id]), brief);
    let deleted = run(&["career-delete", "--profile-id", profile_id]);
    assert_eq!(deleted["deleted_record_ids"].as_array().unwrap().len(), 3);
    let failed = Command::new(env!("CARGO_BIN_EXE_cogctl"))
        .args(["--database", temp.path().join("controller.db").to_str().unwrap(),
            "--sandbox-root", temp.path().join("artifacts").to_str().unwrap(),
            "interview-brief", "--snapshot-id", snapshot_id]).output().unwrap();
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("not found"));
}

#[test]
fn mock_cli_preserves_exact_approval_and_reconciles_without_retry() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = tempfile::tempdir_in(&repo).unwrap();
    let command = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cogctl"))
            .arg("--database").arg(temp.path().join("controller.db"))
            .arg("--sandbox-root").arg(temp.path().join("artifacts"))
            .args(args).current_dir(&repo).output().unwrap()
    };
    let run = |args: &[&str]| {
        let out = command(args);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    let profile = run(&["career-profile-import", "--file", "fixtures/ats/candidate_profile.synthetic.json"]);
    let profile_id = profile["profile_id"].as_str().unwrap();
    let stage = |job| {
        let app = run(&["career-prepare", "--profile-id", profile_id, "--job", job]);
        let snapshot_id = app["snapshot"]["snapshot_id"].as_str().unwrap();
        run(&["career-mock", "start", "--profile-id", profile_id, "--snapshot-id", snapshot_id])
    };

    let ashby = stage("fixtures/ats/ashby_security_sandbox.json");
    assert!(ashby["draft"]["steps"][2]["issues"]["captcha_present_owner_must_complete_manually"].is_string());
    let application = stage("fixtures/ats/greenhouse_systems_rust.json");
    let id = application["draft"]["id"].as_str().unwrap();
    assert_eq!(application["draft"]["state"], "needs_answers");
    let queue = run(&["needs-review"]);
    let item = queue["items"].as_array().unwrap().iter().find(|r| r["review_id"] == id).unwrap();
    assert!(item["summary"].as_str().unwrap().contains("Privacy Notice"));
    assert!(!queue.to_string().contains("PRIVATE_DEMOGRAPHIC_SENTINEL"));
    assert!(!command(&["career-mock", "submit", id, "1"]).status.success());

    let answers_file = temp.path().join("answers.json");
    let answers_path = answers_file.to_str().unwrap();
    let revise = |version, email, city| {
        std::fs::write(&answers_file, serde_json::to_vec(&serde_json::json!({
            "first_name": "Synthetic",
            "last_name": "Candidate",
            "email": email,
            "location_city": city,
            "work_auth_us": "yes",
            "privacy_consent": "yes",
        })).unwrap()).unwrap();
        run(&["career-mock", "revise", id, version, answers_path])
    };
    let invalid = revise("1", "bad-email", "Original city");
    assert!(invalid["draft"]["steps"][0]["issues"]["email"].is_string());
    let ready = revise("2", "candidate@example.invalid", "Original city");
    let digest = ready["draft"]["preview_sha256"].as_str().unwrap();
    assert_eq!(ready["draft"]["state"], "ready_for_approval");
    assert_eq!(ready["draft"]["steps"].as_array().unwrap().len(), 3);
    assert!(ready["draft"]["steps"][1]["values"]["resume_upload"].as_str().unwrap().starts_with("resume_snapshot:"));
    assert_eq!(run(&["career-mock", "approve", id, "3", digest])["draft"]["state"], "approved");
    let changed = revise("4", "candidate@example.invalid", "Changed city");
    let new_digest = changed["draft"]["preview_sha256"].as_str().unwrap();
    assert_ne!(new_digest, digest);
    assert!(!command(&["career-mock", "submit", id, "4"]).status.success());
    assert!(!command(&["career-mock", "approve", id, "5", digest]).status.success());
    run(&["career-mock", "approve", id, "5", new_digest]);
    run(&["pause"]);
    assert!(!command(&["career-mock", "submit", id, "6"]).status.success());
    run(&["resume"]);
    let lost = run(&["career-mock", "submit", id, "6", "--lose-receipt"]);
    assert_eq!(lost["draft"]["state"], "unknown_outcome");
    assert!(lost["receipt"].is_null());
    assert_eq!(run(&["career-mock", "inspect", id]), lost);
    assert_eq!(stage("fixtures/ats/greenhouse_systems_rust.json")["draft"], lost["draft"]);
    assert!(run(&["needs-review"])["items"].as_array().unwrap().iter()
        .any(|item| item["review_id"] == id && item["category"] == "uncertain_outcome"));
    assert!(!command(&["career-mock", "submit", id, "7"]).status.success());
    let confirmed = run(&["career-mock", "reconcile", id, "7"]);
    assert_eq!(confirmed["draft"]["state"], "submitted_confirmed");
    assert_eq!(confirmed["receipt"]["preview_sha256"], new_digest);
    assert_eq!(confirmed["receipt"]["application_id"], id);
    assert!(!command(&["career-mock", "submit", id, "8"]).status.success());
    run(&["career-delete", "--profile-id", profile_id]);
    assert!(!command(&["career-mock", "inspect", id]).status.success());
}

#[test]
fn owner_cli_records_interview_followup_through_inbox_into_today_view() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = tempfile::tempdir_in(&repo).unwrap();
    let command = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cogctl"))
            .arg("--database").arg(temp.path().join("controller.db"))
            .arg("--sandbox-root").arg(temp.path().join("artifacts"))
            .args(args).current_dir(&repo).output().unwrap()
    };
    let run = |args: &[&str]| {
        let out = command(args);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };

    let imported = run(&["career-profile-import", "--file", "fixtures/ats/candidate_profile.synthetic.json"]);
    let profile_id = imported["profile_id"].as_str().unwrap();
    let app = run(&["career-prepare", "--profile-id", profile_id, "--job", "fixtures/ats/lever_distributed_runtime.json"]);
    let snapshot_id = app["snapshot"]["snapshot_id"].as_str().unwrap();

    let followup = run(&[
        "interview-followup",
        "--snapshot-id",
        snapshot_id,
        "--due-date",
        "2026-12-17",
        "--title",
        "Distributed runtime technical screen",
    ]);
    assert_eq!(followup["due_local_date"], "2026-12-17");
    assert_eq!(followup["scope"], "career.inbox");
    assert_eq!(followup["status"], "upcoming");

    // Repeating interview-followup on the same snapshot & date is idempotent
    let followup_repeat = run(&[
        "interview-followup",
        "--snapshot-id",
        snapshot_id,
        "--due-date",
        "2026-12-17",
        "--title",
        "Distributed runtime technical screen",
    ]);
    assert_eq!(followup_repeat["commitment_id"], followup["commitment_id"]);

    let today = run(&["today"]);
    assert!(today["scheduled_items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["item_id"] == followup["commitment_id"] && i["due_display"] == "2026-12-17"));

    // Local-only profile import must still fail closed when --controller-url is supplied
    let remote_import = Command::new(env!("CARGO_BIN_EXE_cogctl"))
        .args([
            "--controller-url",
            "http://127.0.0.1:8787",
            "career-profile-import",
            "--file",
            "fixtures/ats/candidate_profile.synthetic.json",
        ])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(!remote_import.status.success());
}
