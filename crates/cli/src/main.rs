use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Result};
use clap::{Parser, Subcommand};
use cognitive_cli::{execute_operator_command, execute_remote_operator_command, CliCommand};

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
    let cmd = match cli.command {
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
    };

    let result = if let Some(url) = cli.controller_url {
        let token = std::env::var(&cli.auth_token_env).map_err(|_| {
            anyhow!(
                "missing required bearer secret in env var '{}'",
                cli.auth_token_env
            )
        })?;
        execute_remote_operator_command(&url, &token, &cli.sandbox_root, cmd, now_unix_ms())?
    } else {
        execute_operator_command(
            &cli.database,
            &cli.sandbox_root,
            cli.allow_labeled_test_fake,
            cmd,
            now_unix_ms(),
        )?
    };
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}
