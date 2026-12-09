//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]
//! §13.3 Antigravity <-> Codex single-writer lock & bidirectional quota failover tests (T-020).

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

fn launcher_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/agent-failover-launcher.py")
}

#[test]
fn bidirectional_quota_failover_preserves_handoff_and_records_audit() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let repo = temp.path();
    let handoff = repo.join("HANDOFF.md");
    std::fs::write(&handoff, "# Initial Handoff\nstate=start\n").unwrap();

    // 1. Antigravity -> Codex failover on HTTP 429 quota exhaustion.
    let agy_quota_script = repo.join("agy_quota.sh");
    let codex_ok_script = repo.join("codex_ok.sh");
    std::fs::write(
        &agy_quota_script,
        "#!/bin/sh\nset -eu\necho 'agy_step=partial' >> \"$COGNITIVE_HANDOFF_PATH\"\necho 'HTTP 429 quota exhausted' >&2\nexit 42\n",
    )
    .unwrap();
    std::fs::write(
        &codex_ok_script,
        "#!/bin/sh\nset -eu\ntest \"$COGNITIVE_ACTIVE_AGENT\" = 'codex'\ntest \"$COGNITIVE_FAILOVER_FROM\" = 'antigravity'\ngrep -q 'agy_step=partial' \"$COGNITIVE_HANDOFF_PATH\"\necho 'codex_step=completed' >> \"$COGNITIVE_HANDOFF_PATH\"\nexit 0\n",
    )
    .unwrap();

    let out1 = Command::new("python3")
        .arg(launcher_path())
        .args([
            "--repo",
            repo.to_str().unwrap(),
            "--primary",
            "antigravity",
            "--antigravity-cmd",
            &format!("/bin/sh {}", agy_quota_script.display()),
            "--codex-cmd",
            &format!("/bin/sh {}", codex_ok_script.display()),
        ])
        .output()
        .unwrap();
    assert!(
        out1.status.success(),
        "Antigravity -> Codex failover failed: stderr={}",
        String::from_utf8_lossy(&out1.stderr)
    );
    let handoff_text = std::fs::read_to_string(&handoff).unwrap();
    assert!(handoff_text.contains("agy_step=partial"));
    assert!(handoff_text.contains("codex_step=completed"));

    // 2. Reverse direction: Codex -> Antigravity failover on stderr rate-limit marker.
    let codex_quota_script = repo.join("codex_quota.sh");
    let agy_ok_script = repo.join("agy_ok.sh");
    std::fs::write(
        &codex_quota_script,
        "#!/bin/sh\nset -eu\necho 'codex_step2=partial' >> \"$COGNITIVE_HANDOFF_PATH\"\necho 'Error: usage limit reached' >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::write(
        &agy_ok_script,
        "#!/bin/sh\nset -eu\ntest \"$COGNITIVE_ACTIVE_AGENT\" = 'antigravity'\ntest \"$COGNITIVE_FAILOVER_FROM\" = 'codex'\ngrep -q 'codex_step2=partial' \"$COGNITIVE_HANDOFF_PATH\"\necho 'agy_step2=completed' >> \"$COGNITIVE_HANDOFF_PATH\"\nexit 0\n",
    )
    .unwrap();

    let out2 = Command::new("python3")
        .arg(launcher_path())
        .args([
            "--repo",
            repo.to_str().unwrap(),
            "--primary",
            "codex",
            "--antigravity-cmd",
            &format!("/bin/sh {}", agy_ok_script.display()),
            "--codex-cmd",
            &format!("/bin/sh {}", codex_quota_script.display()),
        ])
        .output()
        .unwrap();
    assert!(
        out2.status.success(),
        "Codex -> Antigravity failover failed: stderr={}",
        String::from_utf8_lossy(&out2.stderr)
    );
    let final_handoff = std::fs::read_to_string(&handoff).unwrap();
    assert!(final_handoff.contains("agy_step2=completed"));

    let audit = std::fs::read_to_string(repo.join("var/agent-failover-audit.jsonl")).unwrap();
    assert!(audit.contains("\"event\": \"quota_failover_triggered\""));
    assert!(audit.contains("\"from\": \"antigravity\""));
    assert!(audit.contains("\"from\": \"codex\""));
}

#[test]
fn single_writer_lock_rejects_concurrent_agent_and_non_quota_error_fails_closed() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let repo = temp.path();
    std::fs::write(repo.join("HANDOFF.md"), "# Lock Test\n").unwrap();

    // 1. Spawn a slow primary writer holding the exclusive worktree lock.
    let marker = repo.join("lock_acquired");
    let hold_script = repo.join("hold.sh");
    std::fs::write(
        &hold_script,
        format!("#!/bin/sh\ntouch '{}'\nsleep 1.5\nexit 0\n", marker.display()),
    )
    .unwrap();

    let mut first = Command::new("python3")
        .arg(launcher_path())
        .args([
            "--repo",
            repo.to_str().unwrap(),
            "--primary",
            "antigravity",
            "--antigravity-cmd",
            &format!("/bin/sh {}", hold_script.display()),
            "--codex-cmd",
            "/bin/true",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // Wait until the first writer has acquired the lock.
    for _ in 0..50 {
        if marker.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(marker.exists(), "first writer did not start in time");

    // 2. Concurrent second writer must immediately fail with exit code 73 (LOCK_HELD).
    let second_ran = repo.join("second_ran");
    let second = Command::new("python3")
        .arg(launcher_path())
        .args([
            "--repo",
            repo.to_str().unwrap(),
            "--primary",
            "codex",
            "--antigravity-cmd",
            "/bin/true",
            "--codex-cmd",
            &format!("/bin/sh -c 'touch {}'", second_ran.display()),
        ])
        .output()
        .unwrap();
    assert_eq!(second.status.code(), Some(73));
    assert!(String::from_utf8_lossy(&second.stderr).contains("LOCK_HELD"));
    assert!(!second_ran.exists(), "second writer must never execute while lock is held");

    assert!(first.wait().unwrap().success());

    // 3. Non-quota error must fail closed without invoking standby agent.
    let standby_ran = repo.join("standby_ran");
    let non_quota = Command::new("python3")
        .arg(launcher_path())
        .args([
            "--repo",
            repo.to_str().unwrap(),
            "--primary",
            "antigravity",
            "--antigravity-cmd",
            "/bin/sh -c 'echo ordinary compile error >&2; exit 2'",
            "--codex-cmd",
            &format!("/bin/sh -c 'touch {}'", standby_ran.display()),
        ])
        .output()
        .unwrap();
    assert_eq!(non_quota.status.code(), Some(2));
    assert!(!standby_ran.exists(), "standby must not run on non-quota error");
}
