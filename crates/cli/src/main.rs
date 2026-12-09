use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Result};
use clap::{Parser, Subcommand};
use cognitive_api::RemoteControllerClient;
use cognitive_cli::{execute_operator_command, execute_remote_operator_command, CliCommand};
use cognitive_contracts::ops::{CaptureInboxRequest, ConfirmCommitmentRequest};
use cognitive_contracts::ControllerHost;
use cognitive_controller::ControllerService;
use cognitive_policy::PolicyConfig;

#[derive(Debug, Parser)]
#[command(name = "cogctl", about = "CognitiveOS v3 operator control interface")]
struct Cli {
    #[arg(long, default_value = "./var/controller/cognitive.db")]
    database: PathBuf,

    /// Optional authenticated remote controller URL (e.g. http://127.0.0.1:8787).
    #[arg(long)]
    controller_url: Option<String>,

    #[arg(long, default_value = "COGNITIVE_AUTH_TOKEN")]
    auth_token_env: String,

    #[arg(long, default_value = "./var/worker/artifacts")]
    sandbox_root: PathBuf,

    #[arg(long, default_value = "America/Chicago")]
    timezone: String,

    #[arg(long)]
    allow_labeled_test_fake: bool,

    #[command(subcommand)]
    command: Subcommands,
}

#[derive(Debug, Subcommand)]
enum Subcommands {
    /// Submit a note classification goal (§8.1).
    SubmitNote {
        #[arg(long)]
        request_id: String,
        #[arg(long, default_value = "owner")]
        owner: String,
        #[arg(long, default_value = "notes.local")]
        scope: String,
        #[arg(long)]
        note: PathBuf,
    },
    /// Inspect category, source reference, verified artifact digest, and final state by goal ID.
    GoalStatus {
        #[arg(long)]
        goal_id: String,
    },
    /// Read-only degraded-operation health snapshot (§10.1 — works with inference disabled).
    Health,
    /// Offline Inbox capture (§16.1 — works while workstation is asleep).
    InboxCapture {
        #[arg(long)]
        request_id: String,
        #[arg(long)]
        text: String,
        #[arg(long, default_value = "cli")]
        source: String,
        #[arg(long, default_value = "inbox.personal")]
        scope: String,
        #[arg(long)]
        url_ref: Option<String>,
    },
    /// Confirm an Inbox item into a durable linked commitment (§16.1).
    InboxConfirm {
        #[arg(long)]
        confirm_request_id: String,
        #[arg(long)]
        inbox_id: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        due_date: Option<String>,
    },
    /// Complete a confirmed commitment and record its outcome (§16.1).
    CommitmentComplete {
        #[arg(long)]
        commitment_id: String,
        #[arg(long, default_value = "completed_by_owner")]
        outcome: String,
    },
    /// Today view and template daily briefing (§16.2).
    Today,
    /// Actionable Needs Review queue (§16.3).
    NeedsReview,
    /// Enable emergency global pause (§15).
    Pause {
        #[arg(long, default_value = "operator_requested_pause")]
        reason: String,
    },
    /// Clear global pause.
    Resume,
    /// Execute one leased worker turn.
    RunWorkerOnce {
        #[arg(long, default_value = "workstation-nitro-anv15")]
        worker_id: String,
        #[arg(long, default_value = "http://127.0.0.1:8081/v1/chat/completions")]
        inference_endpoint: String,
        #[arg(long, default_value = "ternary-bonsai-2-9b-ptq1_0")]
        model_id: String,
    },
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let now_ms = now_unix_ms();

    match cli.command {
        Subcommands::Health => {
            if let Some(url) = &cli.controller_url {
                let token = std::env::var(&cli.auth_token_env)
                    .map_err(|_| anyhow!("missing env var '{}'", cli.auth_token_env))?;
                let client = RemoteControllerClient::new(url, token, Duration::from_secs(15))?;
                println!("{}", serde_json::to_string_pretty(&client.system_health(now_ms)?)?);
            } else {
                let ctl = ControllerService::open(
                    &cli.database,
                    PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
                )?;
                println!("{}", serde_json::to_string_pretty(&ctl.health_snapshot(now_ms)?)?);
            }
            return Ok(());
        }
        Subcommands::InboxCapture {
            request_id,
            text,
            source,
            scope,
            url_ref,
        } => {
            let req = CaptureInboxRequest {
                request_id,
                raw_text: text,
                source,
                scope,
                url_ref,
                owner_timezone: cli.timezone,
            };
            if let Some(url) = &cli.controller_url {
                let token = std::env::var(&cli.auth_token_env)
                    .map_err(|_| anyhow!("missing env var '{}'", cli.auth_token_env))?;
                let client = RemoteControllerClient::new(url, token, Duration::from_secs(15))?;
                println!("{}", serde_json::to_string_pretty(&client.capture_inbox(req, now_ms)?)?);
            } else {
                let mut ctl = ControllerService::open(
                    &cli.database,
                    PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
                )?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&ctl.capture_inbox_item(&req, now_ms)?)?
                );
            }
            return Ok(());
        }
        Subcommands::InboxConfirm {
            confirm_request_id,
            inbox_id,
            title,
            due_date,
        } => {
            let req = ConfirmCommitmentRequest {
                confirm_request_id,
                inbox_id,
                title,
                due_local_date: due_date,
                due_at_ms: None,
                is_all_day: true,
                timezone: cli.timezone,
            };
            if let Some(url) = &cli.controller_url {
                let token = std::env::var(&cli.auth_token_env)
                    .map_err(|_| anyhow!("missing env var '{}'", cli.auth_token_env))?;
                let client = RemoteControllerClient::new(url, token, Duration::from_secs(15))?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&client.confirm_commitment(req, now_ms)?)?
                );
            } else {
                let mut ctl = ControllerService::open(
                    &cli.database,
                    PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
                )?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&ctl.confirm_inbox_commitment(&req, now_ms)?)?
                );
            }
            return Ok(());
        }
        Subcommands::CommitmentComplete {
            commitment_id,
            outcome,
        } => {
            if let Some(url) = &cli.controller_url {
                let token = std::env::var(&cli.auth_token_env)
                    .map_err(|_| anyhow!("missing env var '{}'", cli.auth_token_env))?;
                let client = RemoteControllerClient::new(url, token, Duration::from_secs(15))?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &client.complete_commitment(&commitment_id, &outcome, now_ms)?
                    )?
                );
            } else {
                let mut ctl = ControllerService::open(
                    &cli.database,
                    PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
                )?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &ctl.complete_commitment(&commitment_id, &outcome, now_ms)?
                    )?
                );
            }
            return Ok(());
        }
        Subcommands::Today => {
            if let Some(url) = &cli.controller_url {
                let token = std::env::var(&cli.auth_token_env)
                    .map_err(|_| anyhow!("missing env var '{}'", cli.auth_token_env))?;
                let client = RemoteControllerClient::new(url, token, Duration::from_secs(15))?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&client.today_view(&cli.timezone, now_ms)?)?
                );
            } else {
                let ctl = ControllerService::open(
                    &cli.database,
                    PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
                )?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&ctl.build_today_view(&cli.timezone, now_ms)?)?
                );
            }
            return Ok(());
        }
        Subcommands::NeedsReview => {
            if let Some(url) = &cli.controller_url {
                let token = std::env::var(&cli.auth_token_env)
                    .map_err(|_| anyhow!("missing env var '{}'", cli.auth_token_env))?;
                let client = RemoteControllerClient::new(url, token, Duration::from_secs(15))?;
                println!("{}", serde_json::to_string_pretty(&client.needs_review(now_ms)?)?);
            } else {
                let ctl = ControllerService::open(
                    &cli.database,
                    PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
                )?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&ctl.build_needs_review_view(now_ms)?)?
                );
            }
            return Ok(());
        }
        other => {
            let cmd = match other {
                Subcommands::SubmitNote {
                    request_id,
                    owner,
                    scope,
                    note,
                } => CliCommand::SubmitNote {
                    request_id,
                    owner,
                    scope,
                    note_path: note,
                },
                Subcommands::GoalStatus { goal_id } => CliCommand::QueryGoal { goal_id },
                Subcommands::Pause { reason } => CliCommand::SetPause {
                    paused: true,
                    reason: Some(reason),
                },
                Subcommands::Resume => CliCommand::SetPause {
                    paused: false,
                    reason: None,
                },
                Subcommands::RunWorkerOnce {
                    worker_id,
                    inference_endpoint,
                    model_id,
                } => CliCommand::RunWorkerOnce {
                    worker_id,
                    use_labeled_test_fake: cli.allow_labeled_test_fake,
                    inference_endpoint,
                    model_id,
                },
                _ => unreachable!(),
            };

            let result = if let Some(url) = cli.controller_url {
                let token = std::env::var(&cli.auth_token_env)
                    .map_err(|_| anyhow!("missing env var '{}'", cli.auth_token_env))?;
                execute_remote_operator_command(&url, &token, &cli.sandbox_root, cmd, now_ms)?
            } else {
                execute_operator_command(
                    &cli.database,
                    &cli.sandbox_root,
                    cli.allow_labeled_test_fake,
                    cmd,
                    now_ms,
                )?
            };
            println!("{}", serde_json::to_string_pretty(&result)?);
            Ok(())
        }
    }
}
