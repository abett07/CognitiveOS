//! Complete Dream Intelligence, Real Deep Dream Dispatch & Autonomous Skill Acquisition E2E Suite
//! (`T-090..T-092`, §3–§17):
//! - Intelligent Dream Router (`DRM-09`, `DRM-07`, `DRM-10`, `DRM-04`, `DRM-02`, pressure/pause deferral)
//! - `DRM-02` Light, `DRM-05` Associative (zero cross-scope), `DRM-06` Counterfactual (0 effects), `DRM-07` Prospective
//! - `DRM-04` Deep Dream via HTTP inference worker: valid proposal, malformed JSON rejection,
//!   hallucinated source refusal, mid-dream source deletion invalidation, non-loopback denial
//! - `DRM-10` Autonomous Skill Acquisition: real worker tasks -> auto episodes -> skill discovery ->
//!   held-out eval -> exact-digest promotion -> **actual `WorkerRuntime` consumes active skill with
//!   0 LLM calls and records exact skill version + digest in verified artifact** -> rollback!

mod common;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use axum::routing::post;
use axum::{Json, Router};
use cognitive_os::contracts::ops::{CaptureInboxRequest, ConfirmCommitmentRequest};
use cognitive_os::contracts::{ContractError, ControllerHost, SubmitGoalRequest};
use cognitive_os::controller::ControllerService;
use cognitive_os::inference::InferenceBackend;
use cognitive_os::memory::dream_router::DreamRoutingContext;
use cognitive_os::memory::evolution_e3::CandidateEvalInput;
use cognitive_os::policy::PolicyConfig;
use cognitive_worker::{execute_deep_dream_http, ActiveLearnedSkill, WorkerConfig, WorkerRuntime};
use tempfile::TempDir;

struct CountingProjectBackend {
    calls: Arc<AtomicUsize>,
}

impl InferenceBackend for CountingProjectBackend {
    fn backend_id(&self) -> &str {
        "counting_mock:v1"
    }

    fn is_test_fake(&self) -> bool {
        true
    }

    fn health_check(&self) -> Result<(), ContractError> {
        Ok(())
    }

    fn complete_structured_note(
        &self,
        _note_text: &str,
        _repair_hint: Option<&str>,
    ) -> Result<String, ContractError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(r#"{"category":"project"}"#.into())
    }
}

fn note_goal(id: &str, scope: &str, text: &str) -> SubmitGoalRequest {
    SubmitGoalRequest {
        request_id: id.into(),
        owner: "owner".into(),
        scope: scope.into(),
        goal_kind: "classify_note".into(),
        input_ref: format!("fixtures/{id}.txt"),
        input_bytes: text.as_bytes().to_vec(),
        priority: 50,
    }
}

#[test]
fn intelligent_dream_router_all_cycles_and_deep_dream_worker_dispatch() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("controller.db");
    let sandbox = dir.path().join("sandbox");
    std::fs::create_dir_all(&sandbox).expect("sandbox");
    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox, true),
    )
    .expect("open ctl");

    // 1. Router defers while evolution is paused by default
    let ctx = DreamRoutingContext {
        scope: "work.proj".into(),
        workstation_available: true,
        interactive_busy: false,
        free_storage_bytes: 10_000_000_000,
        min_storage_bytes: 1_000_000_000,
        now_ms: 10_000,
    };
    let d_paused = ctl.store().select_next_dream_cycle(&ctx).unwrap();
    assert!(d_paused.deferred && d_paused.reason.contains("evolution_paused"));

    // Opt in
    ctl.store_mut()
        .set_evolution_pause(false, Some("test_opt_in"), 10_000)
        .unwrap();

    // 2. Storage pressure & interactive busy defer optional dreams
    let mut ctx_low_disk = ctx.clone();
    ctx_low_disk.free_storage_bytes = 500_000;
    assert!(ctl
        .store()
        .select_next_dream_cycle(&ctx_low_disk)
        .unwrap()
        .reason
        .contains("storage_pressure"));

    let mut ctx_busy = ctx.clone();
    ctx_busy.interactive_busy = true;
    assert!(ctl
        .store()
        .select_next_dream_cycle(&ctx_busy)
        .unwrap()
        .reason
        .contains("interactive_workload"));

    // 3. Seed episodes in `work.proj` + decoy in `private.other`
    let (ep1, _) = ctl
        .store_mut()
        .record_experience_episode(
            &cognitive_os::memory::evolution::ExperienceEpisodeInput {
                source_event_key: "ev-a".into(),
                goal_id: None,
                task_id: None,
                scope: "work.proj".into(),
                outcome_class: "verified_success".into(),
                evidence_sha256: "1".repeat(64),
                summary: "Deploy milestone checklist completed cleanly".into(),
            },
            10_100,
        )
        .unwrap();
    let (ep2, _) = ctl
        .store_mut()
        .record_experience_episode(
            &cognitive_os::memory::evolution::ExperienceEpisodeInput {
                source_event_key: "ev-b".into(),
                goal_id: None,
                task_id: None,
                scope: "work.proj".into(),
                outcome_class: "verified_success".into(),
                evidence_sha256: "2".repeat(64),
                summary: "Deploy milestone checklist completed cleanly".into(),
            },
            10_200,
        )
        .unwrap();
    let (decoy, _) = ctl
        .store_mut()
        .record_experience_episode(
            &cognitive_os::memory::evolution::ExperienceEpisodeInput {
                source_event_key: "ev-decoy".into(),
                goal_id: None,
                task_id: None,
                scope: "private.other".into(),
                outcome_class: "verified_success".into(),
                evidence_sha256: "3".repeat(64),
                summary: "Deploy milestone secret private medical record".into(),
            },
            10_300,
        )
        .unwrap();

    // Router selects DRM-04 (Deep Dream) when workstation available & 2 episodes exist
    let d_deep = ctl.store().select_next_dream_cycle(&ctx).unwrap();
    assert_eq!(d_deep.selected_cycle.as_deref(), Some("DRM-04"));

    // DRM-02 Light Dream detects duplicate summary
    let light = ctl
        .store_mut()
        .run_light_dream("work.proj", "light-1", 10_400)
        .unwrap();
    assert_eq!(light.duplicate_summaries_found, 1);

    // DRM-05 Associative Dream finds in-scope link and NEVER links `private.other` decoy
    let (_, hyps) = ctl
        .store_mut()
        .run_associative_dream("work.proj", "assoc-1", 10_500)
        .unwrap();
    assert_eq!(hyps.len(), 1);
    assert!(hyps[0].hypothesis_only);
    assert!(hyps[0].episode_a != decoy.episode_id && hyps[0].episode_b != decoy.episode_id);

    // DRM-06 Counterfactual Dream produces simulated_only report with 0 external effects
    let cf = ctl
        .store_mut()
        .run_counterfactual_dream("work.proj", &ep1.episode_id, "cf-1", 10_600)
        .unwrap();
    assert!(cf.simulated_only && !cf.external_effects_executed && cf.estimated_tokens_saved > 0);

    // DRM-07 Prospective Dream identifies real upcoming SQLite commitment due within 48h
    let inb = ctl
        .capture_inbox_item(
            &CaptureInboxRequest {
                request_id: "req-inb-prosp".into(),
                raw_text: "Submit quarterly architecture review".into(),
                source: "cli".into(),
                scope: "work.proj".into(),
                url_ref: None,
                owner_timezone: "America/Chicago".into(),
            },
            10_700,
        )
        .unwrap();
    ctl.confirm_inbox_commitment(
        &ConfirmCommitmentRequest {
            confirm_request_id: "confirm-prosp-1".into(),
            inbox_id: inb.inbox_id,
            title: "Submit quarterly architecture review".into(),
            due_local_date: Some("2026-12-10".into()),
            due_at_ms: Some(10_000 + 3_600_000), // due in 1 hour
            is_all_day: false,
            timezone: "America/Chicago".into(),
        },
        10_800,
    )
    .unwrap();
    let d_prosp = ctl.store().select_next_dream_cycle(&ctx).unwrap();
    assert_eq!(d_prosp.selected_cycle.as_deref(), Some("DRM-07"));
    let (_, upcoming) = ctl
        .store_mut()
        .run_prospective_dream("work.proj", "prosp-1", 10_900)
        .unwrap();
    assert_eq!(upcoming.len(), 1);
    assert!(upcoming[0].contains("quarterly architecture review"));

    // 4. DRM-04 Real HTTP Deep Dream worker dispatch (valid, malformed, hallucinated, mid-dream deletion, non-loopback)
    let non_loopback = execute_deep_dream_http(
        "https://evil.example/v1/chat/completions",
        "m",
        "work.proj",
        &[(ep1.episode_id.clone(), ep1.summary.clone())],
        1_000,
    )
    .unwrap_err();
    assert!(matches!(non_loopback, ContractError::PolicyDenied { .. }));

    let rt = tokio::runtime::Runtime::new().unwrap();
    let ep1_for_srv = ep1.episode_id.clone();
    let ep2_for_srv = ep2.episode_id.clone();
    let (mock_addr, mock_shutdown) = rt.block_on(async move {
        let app = Router::new()
            .route(
                "/v1/valid",
                post(move || {
                    let e1 = ep1_for_srv.clone();
                    let e2 = ep2_for_srv.clone();
                    async move {
                        Json(serde_json::json!({
                            "choices": [{"message": {"content": serde_json::json!({
                                "kind": "memory_correction_proposal",
                                "claim": "Deploy milestone checklist repeats cleanly; extract reusable skill.",
                                "supporting_episode_ids": [e1, e2],
                                "confidence": "high",
                                "uncertainty": "low"
                            }).to_string()}}],
                            "usage": {"prompt_tokens": 70, "completion_tokens": 35}
                        }))
                    }
                }),
            )
            .route(
                "/v1/malformed",
                post(|| async {
                    Json(serde_json::json!({
                        "choices": [{"message": {"content": "NOT VALID JSON AT ALL"}}],
                        "usage": {"prompt_tokens": 10, "completion_tokens": 5}
                    }))
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await
                .unwrap();
        });
        (addr, tx)
    });

    // Malformed model output rejected
    let mal_err = execute_deep_dream_http(
        &format!("http://{mock_addr}/v1/malformed"),
        "mock-4b",
        "work.proj",
        &[(ep1.episode_id.clone(), ep1.summary.clone())],
        2_000,
    )
    .unwrap_err();
    assert!(matches!(mal_err, ContractError::Serialization(_)));

    // Valid Deep Dream output -> commit succeeds
    let snap_ids = vec![ep1.episode_id.clone(), ep2.episode_id.clone()];
    let deep_out = execute_deep_dream_http(
        &format!("http://{mock_addr}/v1/valid"),
        "mock-4b",
        "work.proj",
        &[
            (ep1.episode_id.clone(), ep1.summary.clone()),
            (ep2.episode_id.clone(), ep2.summary.clone()),
        ],
        2_000,
    )
    .expect("valid deep dream");

    // Hallucinated episode ID rejected
    let hall_err = ctl
        .store_mut()
        .commit_deep_dream_proposal(
            "work.proj",
            "deep-hall",
            &snap_ids,
            &["ep-hallucinated-999".into()],
            &deep_out.claim,
            512,
            105,
            11_000,
        )
        .unwrap_err();
    assert!(matches!(hall_err, ContractError::PolicyDenied { .. }));

    // Commit valid Deep Dream proposal
    let (_, prop, created) = ctl
        .store_mut()
        .commit_deep_dream_proposal(
            "work.proj",
            "deep-ok-1",
            &snap_ids,
            &deep_out.supporting_episode_ids,
            &deep_out.claim,
            512,
            deep_out.prompt_tokens + deep_out.completion_tokens,
            11_100,
        )
        .expect("commit deep dream");
    assert!(created && prop.status == "requires_review");

    // Mid-dream source deletion blocks commit of any in-flight dream citing deleted ep2!
    ctl.store_mut()
        .delete_experience_episode(&ep2.episode_id, 11_200)
        .unwrap();
    let del_err = ctl
        .store_mut()
        .commit_deep_dream_proposal(
            "work.proj",
            "deep-after-del",
            &snap_ids,
            &deep_out.supporting_episode_ids,
            &deep_out.claim,
            512,
            105,
            11_300,
        )
        .unwrap_err();
    assert!(matches!(del_err, ContractError::PolicyDenied { .. }));

    let _ = mock_shutdown.send(());
}

#[test]
fn autonomous_skill_acquisition_and_verified_executor_consumption_with_zero_llm_calls() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("controller.db");
    let sandbox = dir.path().join("sandbox");
    std::fs::create_dir_all(&sandbox).expect("sandbox");
    let mut ctl = ControllerService::open(
        &db_path,
        PolicyConfig::strict_local_slice(sandbox.clone(), true),
    )
    .expect("open ctl");

    // H-01: worker registers before claiming.
    common::register_test_worker(&mut ctl, "worker-1", 1_000);

    ctl.store_mut()
        .set_evolution_pause(false, Some("skill_acq_test"), 1_000)
        .unwrap();

    let calls = Arc::new(AtomicUsize::new(0));
    let backend = CountingProjectBackend {
        calls: Arc::clone(&calls),
    };
    let worker = WorkerRuntime::new(WorkerConfig::new("worker-1", sandbox.clone()), &backend);

    // 1. Run 3 repeated real note-classification tasks through WorkerRuntime -> auto-captures 3 episodes!
    for i in 1..=3 {
        ctl.submit_goal_request(
            &note_goal(
                &format!("req-skill-seed-{i}"),
                "notes.local",
                &format!("Milestone sprint roadmap item #{i}"),
            ),
            2_000 + i * 100,
        )
        .unwrap();
        let summary = worker
            .process_next_task(&mut ctl, 2_050 + i * 100)
            .unwrap()
            .expect("completed");
        assert!(summary.result_artifact_ref.is_some());
    }
    assert_eq!(calls.load(Ordering::SeqCst), 3, "Baseline used LLM 3 times");

    // Router automatically selects DRM-10 (Skill Discovery) after 3 verified successes!
    let route = ctl
        .store()
        .select_next_dream_cycle(&DreamRoutingContext {
            scope: "notes.local".into(),
            workstation_available: true,
            interactive_busy: false,
            free_storage_bytes: 10_000_000_000,
            min_storage_bytes: 1_000_000_000,
            now_ms: 3_000,
        })
        .unwrap();
    assert_eq!(route.selected_cycle.as_deref(), Some("DRM-10"));

    // 2. Discover candidate reusable skill from the 3 automatically captured episodes
    let (cand, supporting) = ctl
        .store_mut()
        .discover_skill_candidate_from_episodes(
            "notes.local",
            "fast_note_classifier",
            1,
            "milestone",
            "project",
            3_100,
        )
        .expect("discover skill");
    assert_eq!(supporting.len(), 3);
    assert_eq!(cand.status, "proposed");

    // 3. Independent held-out evaluation passes -> owner promotes exact digest
    let eval = ctl
        .store_mut()
        .evaluate_evolution_candidate(
            &cand.candidate_id,
            &CandidateEvalInput {
                baseline_digest_sha256: "baseline-llm".into(),
                suite_version: "skill-heldout-v1".into(),
                dev_passed: 10,
                dev_total: 10,
                held_out_passed: 10,
                held_out_total: 10,
                min_pass_rate_pct: 90,
            },
            3_200,
        )
        .expect("eval skill");
    assert_eq!(eval.verdict, "pass");

    let promo = ctl
        .store_mut()
        .promote_evolution_candidate(
            &cand.candidate_id,
            &cand.artifact_digest_sha256,
            &eval.eval_id,
            9_999_999_999_999,
            "owner",
            3_300,
        )
        .expect("promote skill");

    // 4. Load active skill into WorkerRuntime and prove production executor consumes it (0 LLM calls!)
    let (active_cand, active_json) = ctl
        .store()
        .get_active_evolution_candidate("skill", "notes.local", "fast_note_classifier")
        .unwrap()
        .expect("active skill");
    let loaded_skill = ActiveLearnedSkill::from_candidate_json(
        &active_cand.name,
        active_cand.version,
        &active_cand.artifact_digest_sha256,
        &active_json,
    )
    .expect("parse active skill");
    let expected_trace_id = loaded_skill.trace_backend_id();

    let calls_before = calls.load(Ordering::SeqCst);
    let skill_worker = WorkerRuntime::new(WorkerConfig::new("worker-1", sandbox.clone()), &backend)
        .with_active_skill(Some(loaded_skill));

    ctl.submit_goal_request(
        &note_goal(
            "req-skill-consumed",
            "notes.local",
            "Milestone Q4 release checklist",
        ),
        4_000,
    )
    .unwrap();
    let res = skill_worker
        .process_next_task(&mut ctl, 4_100)
        .unwrap()
        .expect("completed via learned skill");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        calls_before,
        "Learned skill MUST execute with 0 LLM calls!"
    );

    // Verify the exact skill version and digest are recorded in SQLite GoalSummary & verified artifact!
    assert_eq!(
        res.backend_id.as_deref(),
        Some(expected_trace_id.as_str()),
        "GoalSummary backend_id must record exact skill trace '{expected_trace_id}'"
    );
    let art_json = std::fs::read_to_string(res.result_artifact_ref.as_ref().unwrap()).unwrap();
    assert!(
        art_json.contains(&expected_trace_id),
        "Verified artifact must record exact skill trace '{expected_trace_id}', got: {art_json}"
    );

    // 5. Rollback promotion -> active skill disappears and worker falls back to LLM
    ctl.store_mut()
        .rollback_evolution_promotion(&promo.promotion_id, 5_000)
        .unwrap();
    assert!(ctl
        .store()
        .get_active_evolution_candidate("skill", "notes.local", "fast_note_classifier")
        .unwrap()
        .is_none());
}
