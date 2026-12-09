//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]
//! Phase 10 sandboxed engineering workflow tests using real `git worktree` and `bubblewrap` (`bwrap`).

use std::process::Command;

use cognitive_contracts::{sha256_hex, ContractError};
use cognitive_engineering::{
    evaluate_patch_proposal, run_in_bwrap_sandbox, EngineeringPatchProposal, FileEdit,
    IsolatedWorktree,
};

fn init_sample_git_repo(dir: &std::path::Path) {
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git command");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init", "-q"]);
    run(&["config", "user.email", "owner@example.invalid"]);
    run(&["config", "user.name", "Owner"]);
    std::fs::write(dir.join("calc.sh"), "#!/bin/sh\necho 41\n").unwrap();
    std::fs::write(
        dir.join("test_calc.sh"),
        "#!/bin/sh\nset -eu\nval=$(sh ./calc.sh)\ntest \"$val\" = \"42\"\n",
    )
    .unwrap();
    run(&["add", "calc.sh", "test_calc.sh"]);
    run(&["commit", "-q", "-m", "initial broken calc"]);
}

#[test]
fn sandboxed_patch_proposal_verifies_in_bwrap_produces_diff_and_leaves_repo_clean() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let repo = temp.path().join("repo");
    let staging = temp.path().join("staging");
    std::fs::create_dir_all(&repo).unwrap();
    init_sample_git_repo(&repo);

    let proposal = EngineeringPatchProposal {
        proposal_id: "prop-fix-calc-1".into(),
        summary: "Fix calc.sh to output 42".into(),
        edits: vec![FileEdit {
            relative_path: "calc.sh".into(),
            content: "#!/bin/sh\necho 42\n".into(),
        }],
        verify_command: vec!["/bin/sh".into(), "test_calc.sh".into()],
        timeout_ms: 10_000,
    };

    let result = evaluate_patch_proposal(&repo, &staging, &proposal).unwrap();
    assert!(result.verification.succeeded(), "stderr: {}", result.verification.stderr);
    assert!(result.verification.network_isolated);
    assert_eq!(result.verification.sandbox_backend, "bubblewrap");
    assert!(!result.auto_merged);
    assert!(result.unified_diff.contains("-echo 41"));
    assert!(result.unified_diff.contains("+echo 42"));
    assert_eq!(result.diff_sha256, sha256_hex(result.unified_diff.as_bytes()));

    // Primary repository checkout must remain 100% untouched.
    assert_eq!(
        std::fs::read_to_string(repo.join("calc.sh")).unwrap(),
        "#!/bin/sh\necho 41\n"
    );
    let status = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert!(status.stdout.is_empty());

    // Temporary worktree must be pruned cleanly.
    let wt_list = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["worktree", "list", "--porcelain"])
        .output()
        .unwrap();
    let wt_text = String::from_utf8_lossy(&wt_list.stdout);
    assert_eq!(wt_text.matches("worktree ").count(), 1);
}

#[test]
fn bwrap_sandbox_blocks_host_secrets_host_paths_network_and_enforces_timeout() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let repo = temp.path().join("repo");
    let staging = temp.path().join("staging");
    std::fs::create_dir_all(&repo).unwrap();
    init_sample_git_repo(&repo);

    // Plant a canary file outside the worktree.
    let canary = temp.path().join("host-secret.txt");
    std::fs::write(&canary, "TOP_SECRET_CANARY").unwrap();

    // Set a sensitive env var in the parent process to verify `--clearenv`.
    std::env::set_var("COGNITIVE_SANDBOX_CANARY_TOKEN", "do-not-leak-secret");

    let wt = IsolatedWorktree::create(&repo, &staging).unwrap();

    // 1. Verify secret env var is cleared and canary host file is unreachable inside bwrap.
    let probe_script = format!(
        "if [ -n \"${{COGNITIVE_SANDBOX_CANARY_TOKEN:-}}\" ]; then echo ENV_LEAK; exit 10; fi; \
         if [ -e '{}' ]; then echo FILE_LEAK; exit 11; fi; \
         echo ISOLATED_OK",
        canary.display()
    );
    let iso_report = run_in_bwrap_sandbox(
        wt.path(),
        &["/bin/sh".into(), "-c".into(), probe_script],
        5_000,
    )
    .unwrap();
    assert!(
        iso_report.succeeded(),
        "stdout={} stderr={}",
        iso_report.stdout,
        iso_report.stderr
    );
    assert!(iso_report.stdout.contains("ISOLATED_OK"));

    // 2. Verify network namespace isolation (--unshare-net): bind a TCP listener on host loopback
    // and confirm the sandboxed process cannot reach it.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let net_probe = format!(
        "python3 -c 'import socket; s=socket.create_connection((\"127.0.0.1\", {port}), timeout=1)'"
    );
    let net_report = run_in_bwrap_sandbox(
        wt.path(),
        &["/bin/sh".into(), "-c".into(), net_probe],
        5_000,
    )
    .unwrap();
    assert!(
        !net_report.succeeded(),
        "sandboxed process must not reach host loopback listener"
    );
    drop(listener);

    // 3. Verify timeout enforcement terminates runaway commands.
    let timeout_report = run_in_bwrap_sandbox(
        wt.path(),
        &["/bin/sh".into(), "-c".into(), "sleep 10".into()],
        200,
    )
    .unwrap();
    assert!(timeout_report.timed_out);
    assert!(!timeout_report.succeeded());
}

#[test]
fn patch_proposal_rejects_path_traversal_and_git_metadata_writes() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let repo = temp.path().join("repo");
    let staging = temp.path().join("staging");
    std::fs::create_dir_all(&repo).unwrap();
    init_sample_git_repo(&repo);

    for bad_path in ["../escape.txt", "/etc/passwd", ".git/config", "sub/.git/hooks/pre-commit"] {
        let bad = EngineeringPatchProposal {
            proposal_id: "prop-bad".into(),
            summary: "Attempt forbidden write".into(),
            edits: vec![FileEdit {
                relative_path: bad_path.into(),
                content: "bad".into(),
            }],
            verify_command: vec!["/bin/true".into()],
            timeout_ms: 5_000,
        };
        let err = evaluate_patch_proposal(&repo, &staging, &bad)
            .expect_err(&format!("path '{bad_path}' must be rejected"));
        assert!(
            matches!(err, ContractError::SandboxViolation(_)),
            "expected SandboxViolation for '{bad_path}', got {err:?}"
        );
    }
}
