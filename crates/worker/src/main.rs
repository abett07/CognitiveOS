use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Result};
use clap::{Parser, ValueEnum};
use cognitive_api::workspace_api::{
    split_active_evolution_capabilities, WorkerCapabilitiesResponse,
};
use cognitive_api::RemoteControllerClient;
use cognitive_contracts::ControllerHost;
use cognitive_cognition::classical_ml::NaiveBayesTextClassifier;
use cognitive_cognition::metacognition::{CognitiveBudget, CognitiveSelfModel};
use cognitive_cognition::skill_acquisition::SkillAcquisitionRegistry;
use cognitive_contracts::ops::{
    WorkerRegistration, ACTIVE_PROTOCOL_VERSION, NO_LLM_CAPABILITY, SYSTEM2_CAPABILITY,
};
use cognitive_controller::ControllerService;
use cognitive_inference::{
    FailoverInferenceBackend, InferenceBackend, LabeledFixtureClassifierBackend,
    LocalHttpLlamaBackend, NoLlmInferenceBackend,
};
use cognitive_policy::PolicyConfig;
use cognitive_worker::{ActiveLearnedPrompt, ActiveLearnedSkill, WorkerConfig, WorkerRuntime};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum InferenceProfile {
    Llama,
    Strata,
}

#[derive(Debug, Parser)]
#[command(name = "cognitive-worker", about = "CognitiveOS workstation task executor")]
struct Args {
    /// Local SQLite database path (used only when `--controller-url` is omitted).
    #[arg(long, default_value = "./var/controller/cognitive.db")]
    database: PathBuf,

    /// Authenticated remote controller URL (e.g. http://127.0.0.1:8787 or private Tailscale endpoint).
    #[arg(long)]
    controller_url: Option<String>,

    /// Environment variable holding the >=24-byte bearer secret when `--controller-url` is used.
    #[arg(long, default_value = "COGNITIVE_AUTH_TOKEN")]
    auth_token_env: String,

    #[arg(long, default_value = "./var/worker/artifacts")]
    sandbox_root: PathBuf,

    #[arg(long, default_value = "workstation-nitro-anv15")]
    worker_id: String,

    #[arg(long, default_value = "http://127.0.0.1:8080/v1/chat/completions")]
    inference_endpoint: String,

    #[arg(long, default_value = "bonsai-2.5-27b")]
    model_id: String,

    /// Select the inference profile. Strata is local, single-shot and classification-only.
    #[arg(long, value_enum, default_value = "llama")]
    inference_profile: InferenceProfile,

    /// Explicitly select the budgeted notes.local classification goal for a Strata run.
    #[arg(long)]
    strata_goal_id: Option<String>,

    /// Optional resident fallback endpoint used automatically if primary inference fails.
    #[arg(long)]
    fallback_inference_endpoint: Option<String>,

    /// Model ID reported to the fallback inference endpoint.
    #[arg(long, default_value = "ternary-bonsai-2-4b-ptq1_0")]
    fallback_model_id: String,

    /// HTTP timeout for local inference requests in seconds.
    #[arg(long, default_value_t = 60)]
    inference_timeout_seconds: u64,

    /// Continuous daemon poll interval in seconds (0 = single-shot mode).
    #[arg(long, default_value_t = 0)]
    poll_seconds: u64,

    /// Explicitly enable the labeled synthetic fixture backend for offline test verification.
    #[arg(long)]
    allow_labeled_test_fake: bool,

    /// Explicitly enable LLM-free operational mode (`NoLlmInferenceBackend`, zero LLM calls).
    /// Also enabled when `COGOS_NO_LLM=1`.
    #[arg(long)]
    no_llm: bool,
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn env_flag_enabled(var: &str) -> bool {
    std::env::var(var)
        .ok()
        .map(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

fn load_classical_classifier_from_env() -> Result<Option<NaiveBayesTextClassifier>> {
    let raw_cfg = match std::env::var("COGOS_CLASSICAL_CLASSIFIER_JSON") {
        Ok(v) if !v.trim().is_empty() => v,
        _ => return Ok(None),
    };
    let trimmed = raw_cfg.trim();
    let json_text = if trimmed.starts_with('{') {
        trimmed.to_string()
    } else {
        std::fs::read_to_string(trimmed).map_err(|e| {
            anyhow!(
                "failed to read COGOS_CLASSICAL_CLASSIFIER_JSON path '{}': {e}",
                trimmed
            )
        })?
    };
    let clf: NaiveBayesTextClassifier = serde_json::from_str(&json_text).map_err(|e| {
        anyhow!("failed to parse COGOS_CLASSICAL_CLASSIFIER_JSON as NaiveBayesTextClassifier: {e}")
    })?;
    Ok(Some(clf))
}

/// Fetches controller-authoritative capability and control-plane state over authenticated HTTP
/// (`GET <controller_url>/v1/worker/capabilities`).
///
/// If an older controller (e.g. live Pi v13) returns `404 Not Found`, returns `Ok(None)` so
/// backward compatibility is preserved with an empty ASDA registry. Auth failures (`401`/`403`)
/// and malformed payloads fail closed with an error.
fn fetch_worker_capabilities(
    controller_url: &str,
    bearer_token: &str,
    timeout: Duration,
) -> Result<Option<WorkerCapabilitiesResponse>> {
    let base = controller_url.trim_end_matches('/');
    let url = format!("{base}/v1/worker/capabilities");
    let client = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| anyhow!("init capabilities http client: {e}"))?;
    let resp = client
        .get(&url)
        .bearer_auth(bearer_token)
        .send()
        .map_err(|e| anyhow!("fetch worker capabilities ({url}): {e}"))?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        let body = resp.text().unwrap_or_default();
        return Err(anyhow!(
            "fetch worker capabilities failed with HTTP {status}: {body}"
        ));
    }
    let caps: WorkerCapabilitiesResponse = resp
        .json()
        .map_err(|e| anyhow!("decode worker capabilities JSON: {e}"))?;
    Ok(Some(caps))
}

fn build_inference_backend(args: &Args, no_llm_enabled: bool) -> Result<Box<dyn InferenceBackend>> {
    if no_llm_enabled {
        return Ok(Box::new(NoLlmInferenceBackend));
    }
    if args.allow_labeled_test_fake {
        return Ok(Box::new(LabeledFixtureClassifierBackend::new_deterministic()));
    }
    let timeout = Duration::from_secs(args.inference_timeout_seconds.max(5));
    let primary: Box<dyn InferenceBackend> = Box::new(LocalHttpLlamaBackend::new_loopback(
        args.inference_endpoint.clone(),
        args.model_id.clone(),
        128,
        timeout,
    )?);
    if let Some(fb_endpoint) = args
        .fallback_inference_endpoint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let fallback: Box<dyn InferenceBackend> = Box::new(LocalHttpLlamaBackend::new_loopback(
            fb_endpoint.to_string(),
            args.fallback_model_id.clone(),
            128,
            timeout,
        )?);
        Ok(Box::new(FailoverInferenceBackend::new(primary, fallback)))
    } else {
        Ok(primary)
    }
}

/// Constructs the production daemon `WorkerRuntime` with metacognitive control,
/// controller-authorized ASDA registry (never reading remote SQLite directly),
/// and optional promoted classical classifier (`CLOSE-01` & `CLOSE-02`).
fn build_daemon_worker_runtime<'a>(
    worker_id: String,
    sandbox_root: PathBuf,
    backend: &'a dyn InferenceBackend,
    capabilities: Option<&WorkerCapabilitiesResponse>,
    classical_classifier: Option<NaiveBayesTextClassifier>,
) -> Result<WorkerRuntime<'a>> {
    let asda_registry = match capabilities {
        Some(caps) => SkillAcquisitionRegistry::from_checkpoint_json(&caps.asda_checkpoint_json)
            .map_err(|e| anyhow!("invalid controller asda_checkpoint_json: {e}"))?,
        None => SkillAcquisitionRegistry::default(),
    };

    let permission_epoch = capabilities.map(|c| c.asda_registry_revision).unwrap_or(0);
    let mut self_model = CognitiveSelfModel::new(
        env!("CARGO_PKG_VERSION"),
        backend.backend_id(),
        permission_epoch,
    );
    self_model.workstation_available = backend.health_check().is_ok();
    self_model.global_pause_active = capabilities.is_some_and(|c| c.global_paused);
    self_model.authorized_tools.insert("classify_note".to_string());
    if let Some(caps) = capabilities {
        for skill in &caps.active_asda_skills {
            self_model
                .authorized_tools
                .insert(skill.capability_name.clone());
        }
    }

    let active_prompt = capabilities.and_then(|caps| {
        caps.active_prompts
            .iter()
            .find(|p| p.scope == worker_id || p.scope == "default")
            .or_else(|| caps.active_prompts.first())
            .map(|p| ActiveLearnedPrompt {
                name: p.name.clone(),
                version: p.version,
                artifact_digest_sha256: p.digest_sha256.clone(),
                system_prompt: p.prompt_body.clone(),
            })
    });

    let active_skill = capabilities.and_then(|caps| {
        caps.active_skills
            .iter()
            .filter(|s| s.scope == worker_id || s.scope == "default")
            .chain(caps.active_skills.iter())
            .find_map(|s| {
                ActiveLearnedSkill::from_candidate_json(
                    &s.name,
                    s.version,
                    &s.digest_sha256,
                    &s.skill_body_json,
                )
                .ok()
            })
    });

    Ok(
        WorkerRuntime::new(WorkerConfig::new(worker_id, sandbox_root), backend)
            .with_metacognitive_control(self_model, CognitiveBudget::default())
            .with_asda_registry(asda_registry)
            .with_classical_classifier(classical_classifier)
            .with_active_prompt(active_prompt)
            .with_active_skill(active_skill),
    )
}

fn build_registration(
    worker_id: &str,
    backend: &dyn InferenceBackend,
    poll_seconds: u64,
    now_ms: i64,
) -> WorkerRegistration {
    registration(worker_id, backend, poll_seconds, now_ms, backend.health_check().is_ok())
}

fn registration(
    worker_id: &str,
    backend: &dyn InferenceBackend,
    poll_seconds: u64,
    now_ms: i64,
    model_ready: bool,
) -> WorkerRegistration {
    let ttl_ms = ((poll_seconds.max(5) * 4).max(30) * 1_000) as i64;
    let mut capabilities = vec!["classify_note".to_string()];
    if backend.backend_id() == "no_llm_mode" {
        capabilities.push(NO_LLM_CAPABILITY.to_string());
    } else {
        capabilities.push("inference.local_http".to_string());
        // A healthy local LLM backend provides System 2 inference, which is the
        // capability the gated claim matches against the default task requirement (H-01).
        capabilities.push(SYSTEM2_CAPABILITY.to_string());
    }
    let suspended_reason = if model_ready {
        None
    } else if backend.backend_id() == "no_llm_mode" {
        Some("no_llm_mode_active".to_string())
    } else {
        Some("local_inference_unreachable".to_string())
    };
    WorkerRegistration {
        worker_id: worker_id.to_string(),
        protocol_version: ACTIVE_PROTOCOL_VERSION,
        capabilities,
        model_ready,
        suspended_reason,
        free_storage_bytes: 1024 * 1024 * 1024,
        sampled_at_ms: now_ms,
        heartbeat_ttl_ms: ttl_ms,
    }
}

fn run_strata_once(args: Args) -> Result<()> {
    if args.controller_url.is_some()
        || args.poll_seconds != 0
        || args.allow_labeled_test_fake
        || args.fallback_inference_endpoint.is_some()
    {
        return Err(anyhow!("Strata requires a local single-shot worker without fixture or fallback inference"));
    }
    let goal_id = args.strata_goal_id.as_deref()
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| anyhow!("Strata requires --strata-goal-id"))?;
    let backend = LocalHttpLlamaBackend::new_strata_loopback(
        args.inference_endpoint,
        args.model_id,
        Duration::from_secs(args.inference_timeout_seconds),
    )?;
    let policy = PolicyConfig::strict_local_slice(args.sandbox_root.clone(), false);
    let mut controller = ControllerService::open(&args.database, policy)?;
    if let Some(reason) = controller.store().global_pause_reason()? {
        return Err(cognitive_contracts::ContractError::GlobalPauseActive { reason }.into());
    }
    if controller.store().goal_budget_usage(goal_id)?.is_none() {
        return Err(anyhow!("Strata requires an explicitly budgeted goal"));
    }
    backend.health_check()?;
    std::fs::create_dir_all(&args.sandbox_root)?;
    let now = now_unix_ms();
    let mut record = registration(&args.worker_id, &backend, 0, now, true);
    record.capabilities.retain(|cap| cap != "inference.local_http");
    controller.register_worker_heartbeat(&record, now)?;
    let outcome = WorkerRuntime::process_strata_note_once(
        WorkerConfig::new(args.worker_id, args.sandbox_root),
        &backend,
        &mut controller,
        goal_id,
        now_unix_ms,
    )?;
    println!("{}", serde_json::to_string_pretty(&outcome)?);
    Ok(())
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let args = Args::parse();
    let no_llm_enabled = args.no_llm || env_flag_enabled("COGOS_NO_LLM");
    if args.inference_profile == InferenceProfile::Strata && !no_llm_enabled {
        return run_strata_once(args);
    }
    std::fs::create_dir_all(&args.sandbox_root)?;
    let backend = build_inference_backend(&args, no_llm_enabled)?;
    let classical_classifier = load_classical_classifier_from_env()?;

    if let Some(url) = args.controller_url {
        let token = std::env::var(&args.auth_token_env).map_err(|_| {
            anyhow!(
                "missing required bearer secret in env var '{}'",
                args.auth_token_env
            )
        })?;
        let http_timeout = Duration::from_secs(15);
        let mut remote = RemoteControllerClient::new(url.clone(), token.clone(), http_timeout)?;

        if args.poll_seconds == 0 {
            let now = now_unix_ms();
            let _ = remote.register_worker(
                build_registration(&args.worker_id, backend.as_ref(), 0, now),
                now,
            );
            let caps = fetch_worker_capabilities(&url, &token, http_timeout)?;
            if caps.as_ref().is_some_and(|c| c.global_paused) {
                println!(
                    "{}",
                    serde_json::json!({
                        "status": "paused",
                        "reason": "controller_global_paused"
                    })
                );
                return Ok(());
            }
            let worker = build_daemon_worker_runtime(
                args.worker_id.clone(),
                args.sandbox_root.clone(),
                backend.as_ref(),
                caps.as_ref(),
                classical_classifier,
            )?;
            let outcome = worker.process_next_task(&mut remote, now_unix_ms())?;
            println!("{}", serde_json::to_string_pretty(&outcome)?);
            return Ok(());
        }

        eprintln!(
            "{}",
            serde_json::json!({
                "service": "cognitive-worker",
                "mode": "daemon",
                "worker_id": args.worker_id,
                "poll_seconds": args.poll_seconds,
                "backend_id": backend.backend_id(),
                "no_llm": no_llm_enabled,
                "classical_classifier_loaded": classical_classifier.is_some(),
            })
        );
        let sleep_dur = Duration::from_secs(args.poll_seconds);
        loop {
            let now = now_unix_ms();
            let reg = build_registration(&args.worker_id, backend.as_ref(), args.poll_seconds, now);
            if let Err(err) = remote.register_worker(reg, now) {
                eprintln!(
                    "{}",
                    serde_json::json!({
                        "service": "cognitive-worker",
                        "event": "heartbeat_error",
                        "error": err.to_string(),
                    })
                );
                std::thread::sleep(sleep_dur);
                continue;
            }

            let caps = match fetch_worker_capabilities(&url, &token, http_timeout) {
                Ok(c) => c,
                Err(err) => {
                    eprintln!(
                        "{}",
                        serde_json::json!({
                            "service": "cognitive-worker",
                            "event": "capabilities_sync_error",
                            "error": err.to_string(),
                        })
                    );
                    std::thread::sleep(sleep_dur);
                    continue;
                }
            };

            if caps.as_ref().is_some_and(|c| c.global_paused) {
                eprintln!(
                    "{}",
                    serde_json::json!({
                        "service": "cognitive-worker",
                        "event": "global_paused",
                    })
                );
                std::thread::sleep(sleep_dur);
                continue;
            }

            let worker = match build_daemon_worker_runtime(
                args.worker_id.clone(),
                args.sandbox_root.clone(),
                backend.as_ref(),
                caps.as_ref(),
                classical_classifier.clone(),
            ) {
                Ok(w) => w,
                Err(err) => {
                    eprintln!(
                        "{}",
                        serde_json::json!({
                            "service": "cognitive-worker",
                            "event": "runtime_build_error",
                            "error": err.to_string(),
                        })
                    );
                    std::thread::sleep(sleep_dur);
                    continue;
                }
            };

            loop {
                match worker.process_next_task(&mut remote, now_unix_ms()) {
                    Ok(Some(summary)) => {
                        println!("{}", serde_json::to_string(&summary)?);
                    }
                    Ok(None) => break,
                    Err(err) => {
                        eprintln!(
                            "{}",
                            serde_json::json!({
                                "service": "cognitive-worker",
                                "event": "task_error",
                                "error": err.to_string(),
                            })
                        );
                        break;
                    }
                }
            }
            std::thread::sleep(sleep_dur);
        }
    } else {
        let policy = PolicyConfig::strict_local_slice(
            args.sandbox_root.clone(),
            args.allow_labeled_test_fake,
        );
        let mut controller = ControllerService::open(&args.database, policy)?;
        // H-01: the in-process single-node worker registers like any remote worker, so
        // its claim below goes through the same gated admission contract.
        let now = now_unix_ms();
        controller.register_worker_heartbeat(
            &build_registration(&args.worker_id, backend.as_ref(), 0, now),
            now,
        )?;
        let global_paused = controller.store().global_pause_reason()?.is_some();
        if global_paused {
            println!(
                "{}",
                serde_json::json!({
                    "status": "paused",
                    "reason": "controller_global_paused"
                })
            );
            return Ok(());
        }
        let (rev, registry) = controller.store().load_asda_registry_with_revision()?;
        let checkpoint_json = registry.to_checkpoint_json()?;
        let active_candidates = controller.list_active_evolution_candidates()?;
        let (active_prompts, active_skills) = split_active_evolution_capabilities(active_candidates);
        let local_caps = WorkerCapabilitiesResponse {
            schema_version: u32::try_from(controller.store().current_schema_version()?)?,
            global_paused,
            evolution_paused: controller.store().evolution_status()?.evolution_paused,
            active_asda_skills: Vec::new(),
            asda_registry_revision: rev,
            asda_checkpoint_json: checkpoint_json,
            active_prompts,
            active_skills,
        };
        let worker = build_daemon_worker_runtime(
            args.worker_id.clone(),
            args.sandbox_root.clone(),
            backend.as_ref(),
            Some(&local_caps),
            classical_classifier,
        )?;
        let outcome = worker.process_next_task(&mut controller, now_unix_ms())?;
        println!("{}", serde_json::to_string_pretty(&outcome)?);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn daemon_builder_wires_metacog_no_llm_and_empty_capabilities() {
        let backend = NoLlmInferenceBackend;
        let runtime = build_daemon_worker_runtime(
            "test-worker".to_string(),
            PathBuf::from("./var/test-worker"),
            &backend,
            None,
            None,
        )
        .expect("build daemon runtime");

        let perms = BTreeSet::new();
        let err = runtime
            .execute_acquired_offline_skill("table_to_xlsx_extractor", "t1", "a,b\n1,2", &perms)
            .expect_err("empty registry must fail closed");
        assert!(err.to_string().contains("asda_skill_not_active"));
    }

    #[test]
    fn daemon_builder_wires_active_prompt_and_active_skill_from_capabilities() {
        let backend = NoLlmInferenceBackend;
        let checkpoint_json = SkillAcquisitionRegistry::default()
            .to_checkpoint_json()
            .expect("empty checkpoint");
        let caps = WorkerCapabilitiesResponse {
            schema_version: 16,
            global_paused: false,
            evolution_paused: false,
            active_asda_skills: Vec::new(),
            asda_registry_revision: 0,
            asda_checkpoint_json: checkpoint_json,
            active_prompts: vec![cognitive_api::workspace_api::ActivePromptCapability {
                scope: "default".to_string(),
                name: "note_prompt".to_string(),
                version: 2,
                digest_sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                    .to_string(),
                prompt_body: "Classify strictly.".to_string(),
            }],
            active_skills: vec![cognitive_api::workspace_api::ActiveSkillCapability {
                scope: "default".to_string(),
                name: "okr_skill".to_string(),
                version: 3,
                digest_sha256: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
                    .to_string(),
                skill_body_json: serde_json::json!({
                    "match_keyword": "quarterly_okr",
                    "output_category": "project"
                })
                .to_string(),
            }],
        };

        let _runtime = build_daemon_worker_runtime(
            "test-worker".to_string(),
            PathBuf::from("./var/test-worker"),
            &backend,
            Some(&caps),
            None,
        )
        .expect("build daemon runtime with active prompt & skill");
    }
}
