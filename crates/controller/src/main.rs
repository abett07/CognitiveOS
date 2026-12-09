use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Result};
use clap::Parser;
use cognitive_api::{build_authenticated_router, validate_bind_security, ApiServerState};
use cognitive_controller::ControllerService;
use cognitive_policy::PolicyConfig;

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

    #[arg(long)]
    allow_labeled_test_fake: bool,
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
    let mut policy =
        PolicyConfig::strict_local_slice(args.sandbox_root, args.allow_labeled_test_fake);
    for w_root in args.worker_sandbox_root {
        policy = policy.with_remote_worker_sandbox_root(w_root);
    }
    let mut svc = ControllerService::open(&args.database, policy)?;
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
        let state = ApiServerState::new(svc, token);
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
