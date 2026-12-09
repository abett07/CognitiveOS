//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]
//! End-to-end CLI test for `cogctl engineering-eval` (Phase 10 `git worktree` + `bwrap`).

use std::path::Path;
use std::process::Command;

fn cogctl_bin() -> &'static str {
    env!("CARGO_BIN_EXE_cogctl")
}

fn init_sample_git_repo(dir: &Path) {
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
    std::fs::write(dir.join("app.sh"), "#!/bin/sh\necho bad\n").unwrap();
    std::fs::write(
        dir.join("check.sh"),
        "#!/bin/sh\nset -eu\ntest \"$(sh ./app.sh)\" = \"ok\"\n",
    )
    .unwrap();
    run(&["add", "app.sh", "check.sh"]);
    run(&["commit", "-q", "-m", "init"]);
}

#[test]
fn cogctl_engineering_eval_cli_runs_bwrap_proposal_end_to_end() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let repo = temp.path().join("repo");
    let staging = temp.path().join("staging");
    let proposal_path = temp.path().join("proposal.json");
    std::fs::create_dir_all(&repo).unwrap();
    init_sample_git_repo(&repo);

    let proposal = serde_json::json!({
        "proposal_id": "cli-prop-1",
        "summary": "Fix app.sh to echo ok",
        "edits": [
            {
                "relative_path": "app.sh",
                "content": "#!/bin/sh\necho ok\n"
            }
        ],
        "verify_command": ["/bin/sh", "check.sh"],
        "timeout_ms": 10000
    });
    std::fs::write(&proposal_path, serde_json::to_string_pretty(&proposal).unwrap()).unwrap();

    let out = Command::new(cogctl_bin())
        .args([
            "engineering-eval",
            "--repo",
            repo.to_str().unwrap(),
            "--proposal",
            proposal_path.to_str().unwrap(),
            "--staging-dir",
            staging.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "cogctl engineering-eval failed: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );

    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(parsed["proposal_id"], "cli-prop-1");
    assert_eq!(parsed["auto_merged"], false);
    assert_eq!(parsed["verification"]["sandbox_backend"], "bubblewrap");
    assert_eq!(parsed["verification"]["network_isolated"], true);
    assert_eq!(parsed["verification"]["exit_code"], 0);
    assert!(parsed["unified_diff"].as_str().unwrap().contains("+echo ok"));

    // Source repo must remain completely clean and unchanged.
    assert_eq!(
        std::fs::read_to_string(repo.join("app.sh")).unwrap(),
        "#!/bin/sh\necho bad\n"
    );
}
