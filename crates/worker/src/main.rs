use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Result};
use clap::Parser;
use cognitive_api::RemoteControllerClient;
use cognitive_controller::ControllerService;
use cognitive_inference::{
    InferenceBackend, LabeledFixtureClassifierBackend, LocalHttpLlamaBackend,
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

    #[arg(long, default_value = "http://127.0.0.1:8081/v1/chat/completions")]
    inference_endpoint: String,

    #[arg(long, default_value = "ternary-bonsai-2-9b-ptq1_0")]
    model_id: String,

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

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let args = Args::parse();
    std::fs::create_dir_all(&args.sandbox_root)?;

    let backend: Box<dyn InferenceBackend> = if args.allow_labeled_test_fake {
        Box::new(LabeledFixtureClassifierBackend::new_deterministic())
    } else {
        Box::new(LocalHttpLlamaBackend::new_loopback(
            args.inference_endpoint,
            args.model_id,
            128,
            Duration::from_secs(30),
        )?)
    };

    let worker = WorkerRuntime::new(
        WorkerConfig::new(args.worker_id, args.sandbox_root.clone()),
        backend.as_ref(),
    );

    let outcome = if let Some(url) = args.controller_url {
        let token = std::env::var(&args.auth_token_env).map_err(|_| {
            anyhow!(
                "missing required bearer secret in env var '{}'",
                args.auth_token_env
            )
        })?;
        let mut remote = RemoteControllerClient::new(url, token, Duration::from_secs(15))?;
        worker.process_next_task(&mut remote, now_unix_ms())?
    } else {
        let policy =
            PolicyConfig::strict_local_slice(args.sandbox_root, args.allow_labeled_test_fake);
        let mut controller = ControllerService::open(&args.database, policy)?;
        worker.process_next_task(&mut controller, now_unix_ms())?
    };

    println!("{}", serde_json::to_string_pretty(&outcome)?);
    Ok(())
}
