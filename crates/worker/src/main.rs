use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Result};
use clap::Parser;
use cognitive_api::RemoteControllerClient;
use cognitive_contracts::ops::{WorkerRegistration, ACTIVE_PROTOCOL_VERSION};
use cognitive_controller::ControllerService;
use cognitive_inference::{
    FailoverInferenceBackend, InferenceBackend, LabeledFixtureClassifierBackend,
    LocalHttpLlamaBackend,
};
use cognitive_policy::PolicyConfig;
use cognitive_worker::{WorkerConfig, WorkerRuntime};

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
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn build_registration(
    worker_id: &str,
    backend: &dyn InferenceBackend,
    poll_seconds: u64,
    now_ms: i64,
) -> WorkerRegistration {
    let model_ready = backend.health_check().is_ok();
    let ttl_ms = ((poll_seconds.max(5) * 4).max(30) * 1_000) as i64;
    WorkerRegistration {
        worker_id: worker_id.to_string(),
        protocol_version: ACTIVE_PROTOCOL_VERSION,
        capabilities: vec![
            "classify_note".to_string(),
            "inference.local_http".to_string(),
        ],
        model_ready,
        suspended_reason: if model_ready {
            None
        } else {
            Some("local_inference_unreachable".to_string())
        },
        free_storage_bytes: 1024 * 1024 * 1024,
        sampled_at_ms: now_ms,
        heartbeat_ttl_ms: ttl_ms,
    }
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let args = Args::parse();
    std::fs::create_dir_all(&args.sandbox_root)?;

    let backend: Box<dyn InferenceBackend> = if args.allow_labeled_test_fake {
        Box::new(LabeledFixtureClassifierBackend::new_deterministic())
    } else {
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
            Box::new(FailoverInferenceBackend::new(primary, fallback))
        } else {
            primary
        }
    };

    let worker = WorkerRuntime::new(
        WorkerConfig::new(args.worker_id.clone(), args.sandbox_root.clone()),
        backend.as_ref(),
    );

    if let Some(url) = args.controller_url {
        let token = std::env::var(&args.auth_token_env).map_err(|_| {
            anyhow!(
                "missing required bearer secret in env var '{}'",
                args.auth_token_env
            )
        })?;
        let mut remote = RemoteControllerClient::new(url, token, Duration::from_secs(15))?;

        if args.poll_seconds == 0 {
            let now = now_unix_ms();
            let _ = remote.register_worker(
                build_registration(&args.worker_id, backend.as_ref(), 0, now),
                now,
            );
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
        let policy =
            PolicyConfig::strict_local_slice(args.sandbox_root, args.allow_labeled_test_fake);
        let mut controller = ControllerService::open(&args.database, policy)?;
        let outcome = worker.process_next_task(&mut controller, now_unix_ms())?;
        println!("{}", serde_json::to_string_pretty(&outcome)?);
        Ok(())
    }
}
