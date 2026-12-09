//! [Host: Ubuntu 26.04.1 Workstation] [Fixture: Synthetic]
//! Phase 12 hardened systemd unit validation & online SQLite backup/retention drill (T-021).

use std::path::PathBuf;
use std::process::Command;

use cognitive_contracts::ops::CaptureInboxRequest;
use cognitive_memory::DurableStore;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn backup_and_verify_script_creates_checked_backups_prunes_and_restores() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let db_path = temp.path().join("controller.db");
    let backup_dir = temp.path().join("backups");

    // Seed a real CognitiveOS DurableStore WAL database on ext4.
    let mut store = DurableStore::open(&db_path).unwrap();
    store
        .capture_inbox_item(
            &CaptureInboxRequest {
                request_id: "req-backup-seed".into(),
                scope: "inbox.local".into(),
                source: "cli".into(),
                raw_text: "Verify Phase 12 backup retention tomorrow".into(),
                url_ref: None,
                owner_timezone: "America/Chicago".into(),
            },
            10_000,
        )
        .unwrap();

    let script = repo_root().join("scripts/backup-and-verify.sh");

    // Run 4 sequential backups with --keep 2 (labels ensure deterministic lexicographical order).
    for label in ["01", "02", "03", "04"] {
        let out = Command::new("sh")
            .arg(&script)
            .args([
                "--source",
                db_path.to_str().unwrap(),
                "--backup-dir",
                backup_dir.to_str().unwrap(),
                "--keep",
                "2",
                "--label",
                label,
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "backup {label} failed: stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let mut dbs: Vec<String> = std::fs::read_dir(&backup_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".db"))
        .collect();
    dbs.sort();
    assert_eq!(dbs.len(), 2, "expected exactly 2 retained backups, got {dbs:?}");
    assert!(dbs[0].ends_with("-03.db"), "unexpected retained set: {dbs:?}");
    assert!(dbs[1].ends_with("-04.db"), "unexpected retained set: {dbs:?}");

    // Every retained backup must have a matching valid SHA-256 manifest and reopen cleanly.
    for db_name in &dbs {
        let sha_check = Command::new("sha256sum")
            .current_dir(&backup_dir)
            .args(["-c", "--status", &format!("{db_name}.sha256")])
            .status()
            .unwrap();
        assert!(sha_check.success(), "sha256 mismatch for {db_name}");
    }

    let restored = DurableStore::open(&backup_dir.join(&dbs[1])).unwrap();
    let items = restored.list_inbox_items().unwrap();
    assert_eq!(items.len(), 1);
    assert!(items[0].raw_text.contains("Phase 12 backup retention"));
}

#[test]
fn systemd_service_templates_enforce_hardening_and_zero_inline_secrets() {
    let deploy_dir = repo_root().join("deploy/systemd");
    for unit in [
        "cognitive-controller.service",
        "cognitive-worker.service",
        "cognitive-backup.service",
    ] {
        let text = std::fs::read_to_string(deploy_dir.join(unit))
            .unwrap_or_else(|e| panic!("missing {unit}: {e}"));
        for directive in [
            "NoNewPrivileges=yes",
            "PrivateTmp=yes",
            "ProtectSystem=strict",
            "UMask=0077",
        ] {
            assert!(
                text.contains(directive),
                "{unit} missing hardening directive '{directive}'"
            );
        }
        assert!(
            !text.contains("100.122."),
            "{unit} must not hardcode real Tailscale IPs"
        );
        assert!(
            !text.contains("COGNITIVE_AUTH_TOKEN="),
            "{unit} must not inline auth tokens"
        );
    }

    let timer = std::fs::read_to_string(deploy_dir.join("cognitive-backup.timer")).unwrap();
    assert!(timer.contains("Persistent=true"));
    assert!(timer.contains("Unit=cognitive-backup.service"));
}
