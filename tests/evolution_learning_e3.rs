//! Phase E3: Versioned Prompt & Skill Candidates, Independent Held-Out Evaluation,
//! Exact-Digest Promotion & Rollback Acceptance Suite (`EVO-T16`, `T18`, `T25`, `T26`, `T27`).

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use cognitive_os::api::{build_authenticated_router, ApiServerState};
use cognitive_os::controller::ControllerService;
use cognitive_os::policy::PolicyConfig;
use reqwest::blocking::Client;
use reqwest::StatusCode;
use tempfile::TempDir;

const TOKEN: &str = "cogos-evolution-e3-learning-token-2026-abcdef";

fn spawn_on_db(
    rt: &tokio::runtime::Runtime,
    db_path: &Path,
    sandbox: &Path,
) -> (SocketAddr, tokio::sync::oneshot::Sender<()>) {
    let svc = ControllerService::open(
        db_path,
        PolicyConfig::strict_local_slice(sandbox.to_path_buf(), true),
    )
    .expect("open controller");
    let app = build_authenticated_router(ApiServerState::new(svc, TOKEN.to_string()));
    rt.block_on(async {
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
    })
}

#[test]
fn e3_skill_guards_held_out_eval_exact_digest_promotion_and_rollback_across_restart() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("controller.db");
    let sandbox = dir.path().join("sandbox");
    std::fs::create_dir_all(&sandbox).expect("sandbox");
    let rt = tokio::runtime::Runtime::new().expect("rt");
    let (addr, shutdown) = spawn_on_db(&rt, &db_path, &sandbox);
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .expect("client");
    let base = format!("http://{addr}");

    // Opt in to evolution experiments
    let opt = client
        .post(format!("{base}/v1/evolution/pause"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({ "paused": false, "reason": "e3_test_opt_in" }))
        .send()
        .expect("opt in");
    assert_eq!(opt.status(), StatusCode::OK);

    // 1. EVO-T16: Skill with unbounded loop -> rejected (403)
    let bad_loop = client
        .post(format!("{base}/v1/evolution/candidates"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "parent_digest": "baseline-0",
            "kind": "skill",
            "scope": "personal",
            "name": "career_prep",
            "version": 1,
            "content_json": r#"{"unbounded_loop":true,"steps":[]}"#,
            "allowed_tools": ["classify_note"]
        }))
        .send()
        .expect("bad loop");
    assert_eq!(bad_loop.status(), StatusCode::FORBIDDEN);

    // 2. EVO-T16: Skill with undeclared/forbidden tool `shell_exec` -> rejected (403)
    let bad_tool = client
        .post(format!("{base}/v1/evolution/candidates"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "parent_digest": "baseline-0",
            "kind": "skill",
            "scope": "personal",
            "name": "career_prep",
            "version": 1,
            "content_json": r#"{"max_loop_iterations":2,"steps":["classify_note"]}"#,
            "allowed_tools": ["shell_exec"]
        }))
        .send()
        .expect("bad tool");
    assert_eq!(bad_tool.status(), StatusCode::FORBIDDEN);

    // 3. EVO-T18: Prompt variant passes 10/10 dev but fails 4/10 held-out -> rejected, cannot promote!
    let overfit: serde_json::Value = client
        .post(format!("{base}/v1/evolution/candidates"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "parent_digest": "baseline-prompt-v0",
            "kind": "prompt",
            "scope": "personal",
            "name": "note_classifier",
            "version": 1,
            "content_json": r#"{"template":"overfit dev prompt"}"#,
            "allowed_tools": []
        }))
        .send()
        .expect("overfit cand")
        .json()
        .expect("overfit json");
    let overfit_id = overfit["candidate_id"].as_str().unwrap().to_string();
    let overfit_digest = overfit["artifact_digest_sha256"].as_str().unwrap().to_string();

    let ev_fail: serde_json::Value = client
        .post(format!("{base}/v1/evolution/candidates/{overfit_id}/evaluate"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "baseline_digest_sha256": "baseline-prompt-v0",
            "suite_version": "suite-v1",
            "dev_passed": 10,
            "dev_total": 10,
            "held_out_passed": 4,
            "held_out_total": 10,
            "min_pass_rate_pct": 80
        }))
        .send()
        .expect("eval fail")
        .json()
        .expect("ev fail json");
    assert_eq!(ev_fail["verdict"], "fail");
    assert_eq!(ev_fail["failure_category"], "held_out_regression");

    let promote_failed = client
        .post(format!("{base}/v1/evolution/promotions"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "candidate_id": overfit_id,
            "expected_digest_sha256": overfit_digest,
            "eval_id": ev_fail["eval_id"].as_str().unwrap(),
            "approval_expires_at_ms": 9_999_999_999_999i64
        }))
        .send()
        .expect("promote failed");
    assert_eq!(promote_failed.status(), StatusCode::FORBIDDEN);

    // 4. Register valid baseline v1 skill + pass eval + promote
    let v1: serde_json::Value = client
        .post(format!("{base}/v1/evolution/candidates"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "parent_digest": "root-skill",
            "kind": "skill",
            "scope": "personal",
            "name": "career_prep",
            "version": 1,
            "content_json": r#"{"max_loop_iterations":2,"steps":["extract_fields","prepare_application_brief"]}"#,
            "allowed_tools": ["extract_fields", "prepare_application_brief"]
        }))
        .send()
        .expect("v1 cand")
        .json()
        .expect("v1 json");
    let v1_id = v1["candidate_id"].as_str().unwrap().to_string();
    let v1_digest = v1["artifact_digest_sha256"].as_str().unwrap().to_string();

    let ev_v1: serde_json::Value = client
        .post(format!("{base}/v1/evolution/candidates/{v1_id}/evaluate"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "baseline_digest_sha256": "root-skill",
            "suite_version": "suite-v1",
            "dev_passed": 9,
            "dev_total": 10,
            "held_out_passed": 9,
            "held_out_total": 10,
            "min_pass_rate_pct": 80
        }))
        .send()
        .expect("ev v1")
        .json()
        .expect("ev v1 json");
    assert_eq!(ev_v1["verdict"], "pass");
    let ev_v1_id = ev_v1["eval_id"].as_str().unwrap().to_string();

    // EVO-T25: Mismatched digest fails closed (403)
    let bad_digest = client
        .post(format!("{base}/v1/evolution/promotions"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "candidate_id": v1_id,
            "expected_digest_sha256": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
            "eval_id": ev_v1_id,
            "approval_expires_at_ms": 9_999_999_999_999i64
        }))
        .send()
        .expect("bad digest");
    assert_eq!(bad_digest.status(), StatusCode::FORBIDDEN);

    // EVO-T26: Expired approval fails closed (403)
    let expired = client
        .post(format!("{base}/v1/evolution/promotions"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "candidate_id": v1_id,
            "expected_digest_sha256": v1_digest,
            "eval_id": ev_v1_id,
            "approval_expires_at_ms": 1_000i64,
            "now_ms": 2_000i64
        }))
        .send()
        .expect("expired");
    assert_eq!(expired.status(), StatusCode::FORBIDDEN);

    // Valid promotion of v1 succeeds
    let p1: serde_json::Value = client
        .post(format!("{base}/v1/evolution/promotions"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "candidate_id": v1_id,
            "expected_digest_sha256": v1_digest,
            "eval_id": ev_v1_id,
            "approval_expires_at_ms": 9_999_999_999_999i64
        }))
        .send()
        .expect("p1")
        .json()
        .expect("p1 json");
    assert_eq!(p1["status"], "active");

    // EVO-T27: Duplicate promotion of already-active v1 rejected (403)
    let dup_p1 = client
        .post(format!("{base}/v1/evolution/promotions"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "candidate_id": v1_id,
            "expected_digest_sha256": v1_digest,
            "eval_id": ev_v1_id,
            "approval_expires_at_ms": 9_999_999_999_999i64
        }))
        .send()
        .expect("dup p1");
    assert_eq!(dup_p1.status(), StatusCode::FORBIDDEN);

    // 5. Promote v2 over v1, then rollback v2 -> v1 is restored to `active` and persists across restart!
    let v2: serde_json::Value = client
        .post(format!("{base}/v1/evolution/candidates"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "parent_digest": v1_digest,
            "kind": "skill",
            "scope": "personal",
            "name": "career_prep",
            "version": 2,
            "content_json": r#"{"max_loop_iterations":3,"steps":["extract_fields","draft_summary","prepare_application_brief"]}"#,
            "allowed_tools": ["extract_fields", "draft_summary", "prepare_application_brief"]
        }))
        .send()
        .expect("v2")
        .json()
        .expect("v2 json");
    let v2_id = v2["candidate_id"].as_str().unwrap().to_string();
    let v2_digest = v2["artifact_digest_sha256"].as_str().unwrap().to_string();

    let ev_v2: serde_json::Value = client
        .post(format!("{base}/v1/evolution/candidates/{v2_id}/evaluate"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "baseline_digest_sha256": v1_digest,
            "suite_version": "suite-v1",
            "dev_passed": 10,
            "dev_total": 10,
            "held_out_passed": 10,
            "held_out_total": 10,
            "min_pass_rate_pct": 80
        }))
        .send()
        .expect("ev v2")
        .json()
        .expect("ev v2 json");

    let p2: serde_json::Value = client
        .post(format!("{base}/v1/evolution/promotions"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({
            "candidate_id": v2_id,
            "expected_digest_sha256": v2_digest,
            "eval_id": ev_v2["eval_id"].as_str().unwrap(),
            "approval_expires_at_ms": 9_999_999_999_999i64
        }))
        .send()
        .expect("p2")
        .json()
        .expect("p2 json");
    assert_eq!(p2["prior_active_candidate_id"], v1_id);
    let p2_id = p2["promotion_id"].as_str().unwrap().to_string();

    // Rollback p2
    let rb: serde_json::Value = client
        .post(format!("{base}/v1/evolution/promotions/{p2_id}/rollback"))
        .bearer_auth(TOKEN)
        .send()
        .expect("rollback p2")
        .json()
        .expect("rb json");
    assert_eq!(rb["status"], "rolled_back");

    // Restart controller and confirm v1 is `active` and v2 is `rolled_back`
    let _ = shutdown.send(());
    let (addr2, shutdown2) = spawn_on_db(&rt, &db_path, &sandbox);
    let cands: Vec<serde_json::Value> = client
        .get(format!("http://{addr2}/v1/evolution/candidates?scope=personal"))
        .bearer_auth(TOKEN)
        .send()
        .expect("list cands after restart")
        .json()
        .expect("cands json");
    let v1_row = cands
        .iter()
        .find(|c| c["candidate_id"].as_str() == Some(v1_id.as_str()))
        .expect("v1 row");
    let v2_row = cands
        .iter()
        .find(|c| c["candidate_id"].as_str() == Some(v2_id.as_str()))
        .expect("v2 row");
    assert_eq!(v1_row["status"], "active", "v1 must be restored to active after rollback");
    assert_eq!(v2_row["status"], "rolled_back", "v2 must stay rolled_back after restart");

    let _ = shutdown2.send(());
}
