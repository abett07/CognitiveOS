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

    #[arg(long)]
    allow_labeled_test_fake: bool,
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let args = Args::parse();
    let policy =
        PolicyConfig::strict_local_slice(args.sandbox_root, args.allow_labeled_test_fake);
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
        let router = build_authenticated_router(ApiServerState::new(svc, token));
        axum::serve(listener, router).await?;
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
