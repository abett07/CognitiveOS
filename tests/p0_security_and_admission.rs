//! P0 Security, Encryption, Rotation & Production Admission Tests (`T-064`):
//! - `SEC-02`: ChaCha20-Poly1305 AEAD encrypted backup + PBKDF2 key recovery + tamper/wrong-key rejection
//! - `SEC-03`: Atomic bearer token rotation (`POST /v1/auth/rotate`) immediately revoking old bearer + sessions
//! - `SEC-11/12` + `COG-02`: Production clock-drift & storage-pressure admission guard + changed-deadline replan

use std::time::Duration;

use cognitive_cognition::{GoalNodeSpec, GoalPlanSpec};
use cognitive_os::api::{build_authenticated_router, ApiServerState};
use cognitive_os::contracts::{ContractError, SubmitGoalRequest};
use cognitive_os::controller::ControllerService;
use cognitive_os::memory::encrypted_backup::{export_encrypted_backup, restore_encrypted_backup};
use cognitive_os::memory::DurableStore;
use cognitive_os::policy::PolicyConfig;
use reqwest::blocking::Client;
use reqwest::StatusCode;
use tempfile::TempDir;

const OLD_TOKEN: &str = "cogos-p0-initial-bearer-token-2026-abcdef";
const NEW_TOKEN: &str = "cogos-p0-rotated-bearer-token-2026-xyz987";
const PASSPHRASE: &str = "cogos-test-recovery-passphrase-2026!";

#[test]
fn sec02_encrypted_backup_recovers_state_and_fails_closed_on_wrong_key_or_tamper() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("live.db");
    let sandbox = dir.path().join("sandbox");
    std::fs::create_dir_all(&sandbox).expect("sandbox");

    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox, true),
    )
    .expect("open controller");

    let g = ctl
        .submit_goal_request(
            &SubmitGoalRequest {
                request_id: "req-sec02-1".into(),
                owner: "owner".into(),
                scope: "personal".into(),
                goal_kind: "classify_note".into(),
                input_ref: "fixtures/sec02.txt".into(),
                input_bytes: b"Confidential note protected at rest".to_vec(),
                priority: 50,
            },
            1_000,
        )
        .expect("submit goal");

    let enc_path = dir.path().join("backup.cogosenc");
    // Short passphrase rejected
    let short_err = export_encrypted_backup(ctl.store(), &enc_path, "too-short").unwrap_err();
    assert!(matches!(short_err, ContractError::PolicyDenied { .. }));
    assert!(!enc_path.exists());

    // Valid encrypted export
    let manifest =
        export_encrypted_backup(ctl.store(), &enc_path, PASSPHRASE).expect("export encrypted");
    assert_eq!(manifest.kdf_iterations, 100_000);
    assert!(enc_path.exists());

    // 1. Wrong passphrase MUST fail closed and write zero files
    let bad_restore = dir.path().join("wrong_key.db");
    let err = restore_encrypted_backup(&enc_path, &bad_restore, "wrong-passphrase-that-is-long-enough")
        .unwrap_err();
    assert!(matches!(err, ContractError::Unauthorized(_)));
    assert!(!bad_restore.exists());

    // 2. 1-bit ciphertext tamper MUST fail closed and write zero files
    let tampered_path = dir.path().join("tampered.cogosenc");
    let mut raw = std::fs::read(&enc_path).expect("read enc");
    let last = raw.len() - 1;
    raw[last] ^= 0x01;
    std::fs::write(&tampered_path, &raw).expect("write tampered");
    let tamper_restore = dir.path().join("tamper.db");
    let err = restore_encrypted_backup(&tampered_path, &tamper_restore, PASSPHRASE).unwrap_err();
    assert!(matches!(err, ContractError::Unauthorized(_)));
    assert!(!tamper_restore.exists());

    // 3. Valid recovery restores exact SQLite rows and passes PRAGMA integrity_check
    let good_restore = dir.path().join("restored.db");
    let report =
        restore_encrypted_backup(&enc_path, &good_restore, PASSPHRASE).expect("restore encrypted");
    assert!(report.sqlite_integrity_ok);
    assert_eq!(report.restored_sha256, manifest.plaintext_sha256);

    let restored_store = DurableStore::open(&good_restore).expect("open restored store");
    let restored_goal = restored_store
        .get_goal_summary(&g.goal_id)
        .expect("query restored goal");
    assert_eq!(restored_goal.goal_id, g.goal_id);
}

#[test]
fn sec03_bearer_token_rotation_immediately_revokes_old_bearer_and_sessions() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("controller.db");
    let sandbox = dir.path().join("sandbox");
    std::fs::create_dir_all(&sandbox).expect("sandbox");
    let svc = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox, true),
    )
    .expect("open controller");
    let app = build_authenticated_router(ApiServerState::new(svc, OLD_TOKEN.to_string()));

    let rt = tokio::runtime::Runtime::new().expect("rt");
    let (addr, shutdown) = rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await
                .expect("serve");
        });
        (addr, tx)
    });

    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .expect("client");
    let base = format!("http://{addr}");

    // 1. Obtain a session cookie using OLD_TOKEN
    let login = client
        .post(format!("{base}/v1/auth/session"))
        .json(&serde_json::json!({ "secret": OLD_TOKEN }))
        .send()
        .expect("login");
    assert_eq!(login.status(), StatusCode::OK);
    let cookie = login
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .expect("cookie")
        .split(';')
        .next()
        .unwrap()
        .to_string();

    // 2. Reject short new_token without disrupting OLD_TOKEN
    let bad_rot = client
        .post(format!("{base}/v1/auth/rotate"))
        .bearer_auth(OLD_TOKEN)
        .json(&serde_json::json!({ "new_token": "short" }))
        .send()
        .expect("bad rotate");
    assert_eq!(bad_rot.status(), StatusCode::FORBIDDEN);

    // 3. Rotate to valid NEW_TOKEN -> returns 200 and revokes 1 active session
    let rot = client
        .post(format!("{base}/v1/auth/rotate"))
        .bearer_auth(OLD_TOKEN)
        .json(&serde_json::json!({ "new_token": NEW_TOKEN }))
        .send()
        .expect("rotate");
    assert_eq!(rot.status(), StatusCode::OK);
    let rot_json: serde_json::Value = rot.json().expect("rot json");
    assert_eq!(rot_json["rotated"], true);
    assert_eq!(rot_json["revoked_sessions"], 1);

    // 4. OLD_TOKEN and old session cookie both fail closed with 401
    let old_bearer = client
        .get(format!("{base}/v1/health"))
        .bearer_auth(OLD_TOKEN)
        .send()
        .expect("old bearer");
    assert_eq!(old_bearer.status(), StatusCode::UNAUTHORIZED);

    let old_cookie = client
        .get(format!("{base}/v1/health"))
        .header("Cookie", &cookie)
        .send()
        .expect("old cookie");
    assert_eq!(old_cookie.status(), StatusCode::UNAUTHORIZED);

    // 5. NEW_TOKEN succeeds immediately
    let new_bearer = client
        .get(format!("{base}/v1/health"))
        .bearer_auth(NEW_TOKEN)
        .send()
        .expect("new bearer");
    assert_eq!(new_bearer.status(), StatusCode::OK);

    let _ = shutdown.send(());
}

#[test]
fn sec11_12_admission_guards_and_cog02_changed_deadline_replan() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("controller.db");
    let sandbox = dir.path().join("sandbox");
    std::fs::create_dir_all(&sandbox).expect("sandbox");
    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox, true),
    )
    .expect("open controller");

    // 1. SEC-11 Clock drift exceeds 30s budget -> denied
    let drift_err = ctl
        .admit_worker_schedule(100_000, 150_000, 10_000_000_000, 1_000_000_000, 30_000)
        .unwrap_err();
    assert!(matches!(drift_err, ContractError::PolicyDenied { .. }));

    // 2. SEC-12 Free storage below 1 GiB floor -> denied
    let disk_err = ctl
        .admit_worker_schedule(100_000, 101_000, 200_000_000, 1_000_000_000, 30_000)
        .unwrap_err();
    assert!(matches!(disk_err, ContractError::PolicyDenied { .. }));

    // 3. Within both budgets -> admitted
    ctl.admit_worker_schedule(100_000, 101_000, 10_000_000_000, 1_000_000_000, 30_000)
        .expect("within budget");

    // 4. COG-02 Changed-deadline replan revises unfinished node without touching completed node
    let g = ctl
        .submit_goal_request(
            &SubmitGoalRequest {
                request_id: "req-cog02-replan".into(),
                owner: "owner".into(),
                scope: "personal".into(),
                goal_kind: "classify_note".into(),
                input_ref: "fixtures/replan.txt".into(),
                input_bytes: b"Changed deadline replan test".to_vec(),
                priority: 50,
            },
            1_000,
        )
        .expect("submit goal");
    let spec = GoalPlanSpec {
        nodes: vec![
            GoalNodeSpec {
                node_id: "node-done".into(),
                parent_node_id: None,
                title: "Completed draft".into(),
                action_kind: "scan".into(),
                payload_json: r#"{"deadline":"2026-12-10"}"#.into(),
                depends_on: vec![],
            },
            GoalNodeSpec {
                node_id: "node-open".into(),
                parent_node_id: None,
                title: "Follow-up task".into(),
                action_kind: "write_artifact".into(),
                payload_json: r#"{"deadline":"2026-12-12"}"#.into(),
                depends_on: vec!["node-done".into()],
            },
        ],
    };
    ctl.store_mut()
        .create_goal_plan(&g.goal_id, &spec, 1_100)
        .expect("create plan");
    ctl.store_mut()
        .complete_goal_node("node-done", r#"{"ok":true}"#, 2_000)
        .expect("complete node-done");

    // Replanning completed node fails closed
    let done_err = ctl
        .store_mut()
        .replan_goal_node("node-done", r#"{"deadline":"2026-12-20"}"#, 3_000)
        .unwrap_err();
    assert!(matches!(done_err, ContractError::InvalidState(_)));

    // Replanning unfinished node succeeds and preserves completed sibling
    let revised = ctl
        .store_mut()
        .replan_goal_node("node-open", r#"{"deadline":"2026-12-15"}"#, 3_100)
        .expect("replan open node");
    assert_eq!(revised.payload_json, r#"{"deadline":"2026-12-15"}"#);
}
