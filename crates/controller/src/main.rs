use std::io::Read;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use clap::Parser;
use cognitive_api::{build_authenticated_router, validate_bind_security, ApiServerState};
use cognitive_controller::ControllerService;
use cognitive_policy::PolicyConfig;

mod assistant;

#[derive(Debug, Parser)]
#[command(
    name = "cognitive-controller",
    about = "CognitiveOS persistent controller daemon and authenticated RPC host"
)]
struct Args {
    #[arg(long, default_value = "./var/controller/cognitive.db")]
    database: PathBuf,

    #[arg(long, default_value = "./var/worker/artifacts")]
    sandbox_root: PathBuf,

    /// Optional expected sandbox root path on remote workstation workers (e.g. /home/user/...).
    #[arg(long)]
    worker_sandbox_root: Vec<PathBuf>,

    #[arg(long)]
    expire_stale_now: bool,

    /// Optional bind address (e.g. 127.0.0.1:8787) to run the authenticated HTTP RPC server.
    #[arg(long)]
    serve: Option<SocketAddr>,

    /// Environment variable holding the >=24-byte bearer secret when `--serve` is enabled.
    #[arg(long, default_value = "COGNITIVE_AUTH_TOKEN")]
    auth_token_env: String,

    /// Required to bind `--serve` to a non-loopback private network address (e.g. WireGuard/Tailscale).
    #[arg(long)]
    allow_private_network: bool,

    /// Tick owner-configured note schedules on the running controller.
    #[arg(long, requires = "serve", value_parser = clap::value_parser!(u64).range(1..=3600))]
    standing_tick_seconds: Option<u64>,

    /// Opt in to bounded classical Dream training for the scope in this local evaluation JSON.
    #[arg(long)]
    classical_dream_eval: Option<PathBuf>,

    /// Run one classical Dream tick locally and exit.
    #[arg(long, requires = "classical_dream_eval", conflicts_with = "serve")]
    classical_dream_once: bool,

    #[arg(long)]
    allow_labeled_test_fake: bool,

    /// Optional loopback OpenAI-compatible endpoint for the browser Assistant.
    #[arg(long, requires_all = ["assistant_model", "serve"])]
    assistant_endpoint: Option<String>,

    /// Model ID accepted by the configured loopback Assistant endpoint.
    #[arg(long, requires = "assistant_endpoint")]
    assistant_model: Option<String>,
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

async fn run_standing_scheduler(state: ApiServerState, seconds: u64) -> Result<()> {
    let mut interval = tokio::time::interval(std::time::Duration::from_secs(seconds));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        let result = state.controller.lock()
            .map_err(|_| anyhow!("controller lock poisoned"))?
            .tick_standing_notes(now_unix_ms());
        if let Err(error) = result {
            tracing::warn!(%error, "standing note tick failed");
        }
        let dream_result = state
            .controller
            .lock()
            .map_err(|_| anyhow!("controller lock poisoned"))?
            .tick_scheduled_dreams(now_unix_ms());
        if let Err(error) = dream_result {
            tracing::warn!(%error, "scheduled dream tick failed");
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let args = Args::parse();
    let assistant = match (&args.assistant_endpoint, &args.assistant_model) {
        (Some(_), Some(_)) if std::env::var("COGOS_NO_LLM").as_deref() == Ok("1") => None,
        (Some(endpoint), Some(model)) => Some(assistant::LocalAssistant::new(endpoint, model)?),
        (None, None) => None,
        _ => bail!("Assistant requires both loopback endpoint and model configuration"),
    };
    if args.classical_dream_eval.is_some()
        && args.standing_tick_seconds.is_none()
        && !args.classical_dream_once
    {
        bail!("--classical-dream-eval requires --standing-tick-seconds or --classical-dream-once");
    }
    let mut policy =
        PolicyConfig::strict_local_slice(args.sandbox_root, args.allow_labeled_test_fake);
    for w_root in args.worker_sandbox_root {
        policy = policy.with_remote_worker_sandbox_root(w_root);
    }
    let mut svc = ControllerService::open(&args.database, policy)?;
    if let Some(path) = &args.classical_dream_eval {
        const MAX_EVAL_FILE_BYTES: u64 = 1024 * 1024;
        let file = std::fs::File::open(path).context("open classical dream evaluation file")?;
        if !file.metadata()?.is_file() {
            bail!("classical dream evaluation must be a regular file");
        }
        let mut bytes = Vec::new();
        file.take(MAX_EVAL_FILE_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_EVAL_FILE_BYTES {
            bail!("classical dream evaluation file exceeds 1 MiB");
        }
        let evaluation = serde_json::from_slice(&bytes)
            .map_err(|_| anyhow!("invalid classical dream evaluation JSON"))?;
        svc.configure_classical_dream(evaluation)?;
    }
    if args.classical_dream_once {
        let outcome = svc.tick_classical_dream(now_unix_ms())?;
        println!("{}", serde_json::json!({
            "run": outcome.map(|run| serde_json::json!({
                "run_id": run.run_id,
                "status": run.dream_status,
                "tokens_used": run.llm_tokens_used,
                "candidate_id": run.registered_candidate_id,
            })),
        }));
        return Ok(());
    }
    let expired = if args.expire_stale_now {
        svc.expire_stale_leases(now_unix_ms())?
    } else {
        0
    };

    if let Some(bind_addr) = args.serve {
        let token = std::env::var(&args.auth_token_env).map_err(|_| {
            anyhow!(
                "missing required bearer secret in env var '{}'",
                args.auth_token_env
            )
        })?;
        validate_bind_security(bind_addr, &token, args.allow_private_network)?;
        let listener = tokio::net::TcpListener::bind(bind_addr).await?;
        let actual_addr = listener.local_addr()?;
        println!(
            "{}",
            serde_json::json!({
                "service": "cognitive-controller",
                "mode": "authenticated_http",
                "bind_addr": actual_addr,
                "database": args.database,
                "expired_leases_requeued": expired,
            })
        );
        let enabled = assistant.is_some();
        let state = ApiServerState::new(svc, token).with_assistant_enabled(enabled);
        let _assistant = assistant.map(|assistant| tokio::spawn(assistant.run(state.clone())));
        let router = build_authenticated_router(state.clone());
        let serve = async { axum::serve(listener, router).await };
        let maintenance = async {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                if let Ok(mut ctl) = state.controller.lock() {
                    if let Err(error) = ctl.consolidate_world(now_unix_ms()) {
                        tracing::warn!(%error, "memory consolidation failed");
                    }
                }
            }
        };
        tokio::pin!(maintenance);
        if let Some(seconds) = args.standing_tick_seconds {
            let scheduler = run_standing_scheduler(state.clone(), seconds);
            tokio::select! {
                _ = &mut maintenance => unreachable!(),
                result = serve => result?,
                result = scheduler => result?,
            }
        } else {
            tokio::select! {
                _ = &mut maintenance => unreachable!(),
                result = serve => result?,
            }
        }
        return Ok(());
    }

    println!(
        "{}",
        serde_json::json!({
            "service": "cognitive-controller",
            "status": "ready",
            "database": args.database,
            "expired_leases_requeued": expired,
        })
    );
    Ok(())
}
