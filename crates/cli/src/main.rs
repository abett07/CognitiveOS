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
    /// Inspect and maintain the owner's local memory.
    Memory {
        #[command(subcommand)]
        command: MemoryCommand,
    },
    /// Manage owner-configured standing note classification on the local controller.
    StandingNote {
        #[command(subcommand)]
        command: StandingNoteCommand,
    },
    /// Run the local synthetic ATS workflow.
    CareerMock {
        #[command(subcommand)]
        command: MockCommand,
    },
    /// Import a local profile explicitly supplied by the owner (not web/model confirmation).
    CareerProfileImport {
        #[arg(long)]
        file: PathBuf,
    },
    /// Prepare a local application snapshot and field review plan; never submits a form.
    CareerPrepare {
        #[arg(long)]
        profile_id: String,
        #[arg(long)]
        job: PathBuf,
    },
    /// Render a local editable template from an exact saved application snapshot.
    InterviewBrief {
        #[arg(long)]
        snapshot_id: String,
    },
    /// Record an interview or follow-up date linked to an application snapshot through the Inbox workflow (§16.4).
    InterviewFollowup {
        #[arg(long)]
        snapshot_id: String,
        #[arg(long)]
        due_date: String,
        #[arg(long)]
        title: Option<String>,
    },
    /// Delete a retained career source and its derived records, retaining tombstones.
    CareerDelete {
        #[arg(long)]
        profile_id: String,
    },
    /// Evaluate a bounded engineering patch proposal in a detached Git worktree and `bwrap --unshare-net` sandbox (§7, §11).
    EngineeringEval {
        #[arg(long)]
        repo: PathBuf,
        #[arg(long)]
        proposal: PathBuf,
        #[arg(long)]
        staging_dir: Option<PathBuf>,
    },
    /// Preview a hierarchical goal plan DAG without mutating durable state or executing effects (AGT-08).
    PlanPreview {
        #[arg(long)]
        file: PathBuf,
    },
    /// Persist a validated hierarchical goal plan DAG for an existing goal (COG-01, AGT-01).
    PlanCreate {
        #[arg(long)]
        goal_id: String,
        #[arg(long)]
        file: PathBuf,
    },
    /// Inspect persisted hierarchical goal plan nodes and dependencies.
    PlanStatus {
        #[arg(long)]
        goal_id: String,
    },
    /// Revoke a worker device ID so it cannot register or claim tasks even after reconnect (SEC-02).
    WorkerRevoke {
        #[arg(long)]
        worker_id: String,
        #[arg(long)]
        reason: String,
    },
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
    /// Scoped universal search across memory, goals, and inbox (UI-03).
    Search {
        #[arg(long)]
        query: String,
        #[arg(long, default_value = "personal")]
        scopes: String,
        #[arg(long, default_value_t = 25)]
        limit: usize,
    },
    /// List installed external connectors and lifecycle states (INT-01).
    ConnectorList,
    /// Install an external connector in disabled-by-default state (INT-01).
    ConnectorInstall {
        #[arg(long)]
        id: String,
        #[arg(long)]
        kind: String,
        #[arg(long)]
        display_name: Option<String>,
        #[arg(long, default_value = "research")]
        scopes: String,
    },
    /// Explicitly opt in / enable a non-revoked external connector (INT-01).
    ConnectorEnable {
        #[arg(long)]
        id: String,
    },
    /// Disable an enabled external connector without revoking history.
    ConnectorDisable {
        #[arg(long)]
        id: String,
    },
    /// Permanently revoke an external connector and scrub local token refs (INT-01).
    ConnectorRevoke {
        #[arg(long)]
        id: String,
        #[arg(long, default_value = "operator_revoked")]
        reason: String,
    },
    /// Inspect a Kanban project board and its lane items (PERS-13).
    ProjectBoard {
        #[arg(long)]
        project_id: String,
    },
    /// List append-only decision journal entries in a scope (PERS-08).
    DecisionList {
        #[arg(long, default_value = "personal")]
        scope: String,
    },
    /// Bounded local document QA returning matched page/section provenance or abstaining (MM-06).
    DocQa {
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        query: String,
        #[arg(long, default_value_t = 65536)]
        max_bytes: usize,
    },
    /// Generate a validated editable Markdown or RFC 4180 CSV file from a JSON spec (MM-08).
    DocGenerate {
        #[arg(long)]
        format: String,
        #[arg(long)]
        spec: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum MockCommand {
    Start {
        #[arg(long)]
        profile_id: String,
        #[arg(long)]
        snapshot_id: String,
    },
    Inspect {
        id: String,
    },
    /// Replace the complete set of owner overrides in a JSON field-to-answer map.
    Revise {
        id: String,
        version: i64,
        answers: PathBuf,
    },
    Approve {
        id: String,
        version: i64,
        preview_sha256: String,
    },
    Submit {
        id: String,
        version: i64,
        #[arg(long)]
        lose_receipt: bool,
    },
    Reconcile {
        id: String,
        version: i64,
    },
}

fn run_mock(
    store: &mut cognitive_memory::DurableStore,
    command: MockCommand,
    now_ms: i64,
) -> Result<serde_json::Value> {
    use cognitive_memory::career_ops::MockDecision;
    let (draft, receipt) = match command {
        MockCommand::Start { profile_id, snapshot_id } => {
            (store.start_mock_application(&profile_id, &snapshot_id, now_ms)?, None)
        }
        MockCommand::Inspect { id } => store.inspect_mock_application(&id)?,
        MockCommand::Revise { id, version, answers } => {
            let answers = serde_json::from_slice(&std::fs::read(answers)?)?;
            store.decide_mock_application(&id, version, MockDecision::Revise(&answers), now_ms)?
        }
        MockCommand::Approve { id, version, preview_sha256 } => store.decide_mock_application(
            &id, version, MockDecision::Approve(&preview_sha256), now_ms,
        )?,
        MockCommand::Submit { id, version, lose_receipt } => store.decide_mock_application(
            &id, version, MockDecision::Submit { lose_receipt }, now_ms,
        )?,
        MockCommand::Reconcile { id, version } => store.decide_mock_application(
            &id, version, MockDecision::Reconcile, now_ms,
        )?,
    };
    Ok(serde_json::json!({ "draft": draft, "receipt": receipt }))
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Subcommand)]
enum StandingNoteCommand {
    /// Freeze a local note and register a schedule from its JSON file.
    Register {
        #[arg(long)]
        schedule: PathBuf,
        #[arg(long)]
        on_review_request: bool,
        #[arg(long)]
        note: PathBuf,
    },
    /// Ingest a typed local review request from JSON.
    Observe { file: PathBuf },
    Status { id: String },
    /// Stop creating new occurrences. Existing tasks retain their state.
    Stop { id: String },
    /// Queue due occurrences now, using the controller's clock.
    Tick,
}

#[derive(Debug, Subcommand)]
enum MemoryCommand {
    /// Consolidate up to 16 changed or expired contexts while idle.
    Consolidate,
    /// Record an owner-confirmed fact from JSON, optionally correcting a previous source.
    Record { file: PathBuf, #[arg(long)] replaces: Option<String> },
    /// Resolve one subject/relation in an exact scope, with supporting sources.
    Lookup { scope: String, subject: String, relation: String },
    /// Export ranked FTS5 hits as JSON, bounded by the serialized byte budget.
    Search {
        scope: String, query: String,
        #[arg(long, default_value_t = 8192, value_parser = clap::value_parser!(u32).range(2..=65536))]
        max_bytes: u32,
        #[arg(long)]
        private_career: bool,
    },
    /// Delete an owner fact and its tracked derivatives.
    Forget { id: String },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let now_ms = now_unix_ms();

    match cli.command {
        Subcommands::Memory { command } => {
            if cli.controller_url.is_some() {
                return Err(anyhow!("memory commands require the local owner CLI"));
            }
            let mut store = cognitive_memory::DurableStore::open(&cli.database)?;
            let result = match command {
                MemoryCommand::Consolidate => serde_json::json!({ "contexts_updated": store.consolidate_world(now_ms)? }),
                MemoryCommand::Record { file, replaces } => {
                    let fact = serde_json::from_slice(&std::fs::read(file)?)?;
                    serde_json::json!({ "record_id": store.record_owner_fact(&fact, replaces.as_deref(), now_ms)? })
                }
                MemoryCommand::Lookup { scope, subject, relation } => {
                    serde_json::to_value(store.world_answer(&scope, &subject, &relation, now_ms)?)?
                }
                MemoryCommand::Search { scope, query, private_career, max_bytes } => {
                    let hits = store.search_memory_scoped(&query, &[&scope], private_career, now_ms, 32)?;
                    let mut used = 2;
                    let mut selected = Vec::new();
                    for hit in hits {
                        let value = serde_json::to_value(hit)?;
                        let size = serde_json::to_vec(&value)?.len() + usize::from(!selected.is_empty());
                        if used + size <= max_bytes as usize {
                            used += size;
                            selected.push(value);
                        }
                    }
                    serde_json::Value::Array(selected)
                }
                MemoryCommand::Forget { id } => serde_json::to_value(store.forget_owner_fact(&id, now_ms)?)?,
            };
            println!("{}", serde_json::to_string(&result)?);
            return Ok(());
        }

        Subcommands::StandingNote { command } => {
            if cli.controller_url.is_some() {
                return Err(anyhow!("standing note commands require the local owner CLI"));
            }
            let mut ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            let store = ctl.store_mut();
            let result = match command {
                StandingNoteCommand::Register { schedule, note, on_review_request } => {
                    let schedule = serde_json::from_slice(&std::fs::read(schedule)?)?;
                    let input = std::fs::read(note)?;
                    serde_json::to_value(store.register_note_trigger(&schedule, &input, on_review_request)?)?
                }
                StandingNoteCommand::Observe { file } => {
                    let event = serde_json::from_slice(&std::fs::read(file)?)?;
                    serde_json::json!({ "accepted": store.observe_standing_note(&event, now_ms)? })
                }
                StandingNoteCommand::Status { id } => serde_json::to_value(store.standing_note_status(&id)?)?,
                StandingNoteCommand::Stop { id } => serde_json::to_value(store.stop_standing_note(&id)?)?,
                StandingNoteCommand::Tick => serde_json::json!({
                    "queued_goal_ids": store.tick_standing_notes(now_ms)?,
                }),
            };
            println!("{}", serde_json::to_string_pretty(&result)?);
            return Ok(());
        }

        Subcommands::CareerProfileImport { .. } | Subcommands::CareerDelete { .. }
            if cli.controller_url.is_some() =>
        {
            return Err(anyhow!(
                "profile import and source deletion stay local to the owner CLI"
            ));
        }
        Subcommands::CareerMock { command } => {
            if let Some(url) = &cli.controller_url {
                let token = std::env::var(&cli.auth_token_env)
                    .map_err(|_| anyhow!("missing env var '{}'", cli.auth_token_env))?;
                let client = RemoteControllerClient::new(url, token, Duration::from_secs(15))?;
                let val = match command {
                    MockCommand::Start {
                        profile_id,
                        snapshot_id,
                    } => serde_json::json!({
                        "draft": client.start_mock_application(&profile_id, &snapshot_id, now_ms)?,
                        "receipt": null
                    }),
                    MockCommand::Inspect { id } => {
                        serde_json::to_value(client.inspect_mock_application(&id)?)?
                    }
                    MockCommand::Revise {
                        id,
                        version,
                        answers,
                    } => {
                        let answers = serde_json::from_slice(&std::fs::read(answers)?)?;
                        serde_json::to_value(client.decide_mock_application(
                            &id,
                            version,
                            cognitive_career::MockDecisionWire::Revise { answers },
                            now_ms,
                        )?)?
                    }
                    MockCommand::Approve {
                        id,
                        version,
                        preview_sha256,
                    } => serde_json::to_value(client.decide_mock_application(
                        &id,
                        version,
                        cognitive_career::MockDecisionWire::Approve { preview_sha256 },
                        now_ms,
                    )?)?,
                    MockCommand::Submit {
                        id,
                        version,
                        lose_receipt,
                    } => serde_json::to_value(client.decide_mock_application(
                        &id,
                        version,
                        cognitive_career::MockDecisionWire::Submit { lose_receipt },
                        now_ms,
                    )?)?,
                    MockCommand::Reconcile { id, version } => {
                        serde_json::to_value(client.decide_mock_application(
                            &id,
                            version,
                            cognitive_career::MockDecisionWire::Reconcile,
                            now_ms,
                        )?)?
                    }
                };
                println!("{}", serde_json::to_string_pretty(&val)?);
                return Ok(());
            }
            let mut ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&run_mock(ctl.store_mut(), command, now_ms)?)?
            );
            return Ok(());
        }
        Subcommands::CareerProfileImport { file } => {
            let profile: cognitive_career::CandidateProfile =
                serde_json::from_slice(&std::fs::read(file)?)?;
            let mut ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            let profile_id = ctl.store_mut().save_candidate_profile(&profile, now_ms)?;
            println!("{}", serde_json::json!({ "profile_id": profile_id }));
            return Ok(());
        }
        Subcommands::CareerPrepare { profile_id, job } => {
            let job = cognitive_career::JobPosting::parse_json(&std::fs::read_to_string(job)?)?;
            if let Some(url) = &cli.controller_url {
                let token = std::env::var(&cli.auth_token_env)
                    .map_err(|_| anyhow!("missing env var '{}'", cli.auth_token_env))?;
                let client = RemoteControllerClient::new(url, token, Duration::from_secs(15))?;
                let res = client.prepare_career_application(&profile_id, job, false, now_ms)?;
                println!("{}", serde_json::to_string_pretty(&res.prepared)?);
                return Ok(());
            }
            let mut ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&ctl.prepare_career_application(
                    &profile_id,
                    &job,
                    now_ms
                )?)?
            );
            return Ok(());
        }
        Subcommands::InterviewBrief { snapshot_id } => {
            if let Some(url) = &cli.controller_url {
                let token = std::env::var(&cli.auth_token_env)
                    .map_err(|_| anyhow!("missing env var '{}'", cli.auth_token_env))?;
                let client = RemoteControllerClient::new(url, token, Duration::from_secs(15))?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&client.prepare_interview_brief(&snapshot_id, now_ms)?)?
                );
                return Ok(());
            }
            let mut ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&ctl.prepare_interview_brief(&snapshot_id, now_ms)?)?
            );
            return Ok(());
        }
        Subcommands::InterviewFollowup {
            snapshot_id,
            due_date,
            title,
        } => {
            if let Some(url) = &cli.controller_url {
                let token = std::env::var(&cli.auth_token_env)
                    .map_err(|_| anyhow!("missing env var '{}'", cli.auth_token_env))?;
                let client = RemoteControllerClient::new(url, token, Duration::from_secs(15))?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&client.record_interview_followup(
                        &snapshot_id,
                        title,
                        &due_date,
                        &cli.timezone,
                        now_ms,
                    )?)?
                );
                return Ok(());
            }
            let mut ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&ctl.store_mut().record_interview_followup(
                    &snapshot_id,
                    title.as_deref(),
                    &due_date,
                    &cli.timezone,
                    now_ms,
                )?)?
            );
            return Ok(());
        }
        Subcommands::EngineeringEval {
            repo,
            proposal,
            staging_dir,
        } => {
            let raw = std::fs::read_to_string(&proposal)?;
            let parsed: cognitive_engineering::EngineeringPatchProposal =
                serde_json::from_str(&raw)?;
            let staging = staging_dir
                .unwrap_or_else(|| cli.sandbox_root.join("engineering-staging"));
            let result =
                cognitive_engineering::evaluate_patch_proposal(&repo, &staging, &parsed)?;
            println!("{}", serde_json::to_string_pretty(&result)?);
            return Ok(());
        }
        Subcommands::PlanPreview { file } => {
            let raw = std::fs::read_to_string(&file)?;
            let spec: cognitive_cognition::GoalPlanSpec = serde_json::from_str(&raw)?;
            let preview = cognitive_cognition::preview_plan(&spec)?;
            println!("{}", serde_json::to_string_pretty(&preview)?);
            return Ok(());
        }
        Subcommands::PlanCreate { goal_id, file } => {
            let raw = std::fs::read_to_string(&file)?;
            let spec: cognitive_cognition::GoalPlanSpec = serde_json::from_str(&raw)?;
            let mut ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            let view = ctl.store_mut().create_goal_plan(&goal_id, &spec, now_ms)?;
            println!("{}", serde_json::to_string_pretty(&view)?);
            return Ok(());
        }
        Subcommands::PlanStatus { goal_id } => {
            let ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            let view = ctl.store().get_goal_plan(&goal_id)?;
            println!("{}", serde_json::to_string_pretty(&view)?);
            return Ok(());
        }
        Subcommands::WorkerRevoke { worker_id, reason } => {
            let mut ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            ctl.store_mut().revoke_worker(&worker_id, &reason, now_ms)?;
            println!(
                "{}",
                serde_json::json!({
                    "revoked": true,
                    "worker_id": worker_id,
                    "reason": reason
                })
            );
            return Ok(());
        }
        Subcommands::CareerDelete { profile_id } => {
            let mut ctl = ControllerService::open(&cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake))?;
            ctl.store().candidate_profile(&profile_id)?;
            let deleted = ctl.store_mut().delete_memory_cascade(&profile_id, "owner_delete_career_source", now_ms)?;
            println!("{}", serde_json::json!({ "deleted_record_ids": deleted }));
            return Ok(());
        }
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
        Subcommands::Search {
            query,
            scopes,
            limit,
        } => {
            let scope_vec: Vec<String> = scopes
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect();
            let scope_refs: Vec<&str> = scope_vec.iter().map(String::as_str).collect();
            let ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&ctl.store().universal_search(
                    &scope_refs,
                    &query,
                    limit
                )?)?
            );
            return Ok(());
        }
        Subcommands::ConnectorList => {
            let ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&ctl.store().list_connectors()?)?
            );
            return Ok(());
        }
        Subcommands::ConnectorInstall {
            id,
            kind,
            display_name,
            scopes,
        } => {
            let scope_vec: Vec<String> = scopes
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect();
            let mut ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            let label = display_name.unwrap_or_else(|| id.clone());
            println!(
                "{}",
                serde_json::to_string_pretty(&ctl.store_mut().install_connector(
                    &id,
                    &kind,
                    &label,
                    &scope_vec,
                    None,
                    now_ms,
                )?)?
            );
            return Ok(());
        }
        Subcommands::ConnectorEnable { id } => {
            let mut ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&ctl.store_mut().set_connector_enabled(
                    &id, true, now_ms
                )?)?
            );
            return Ok(());
        }
        Subcommands::ConnectorDisable { id } => {
            let mut ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&ctl.store_mut().set_connector_enabled(
                    &id, false, now_ms
                )?)?
            );
            return Ok(());
        }
        Subcommands::ConnectorRevoke { id, reason } => {
            let mut ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            let view = ctl.store_mut().revoke_connector(&id, now_ms)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "connector": view,
                    "reason": reason
                }))?
            );
            return Ok(());
        }
        Subcommands::ProjectBoard { project_id } => {
            let ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&ctl.store().get_project_board(&project_id)?)?
            );
            return Ok(());
        }
        Subcommands::DecisionList { scope } => {
            let ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&ctl.store().list_decisions(&scope)?)?
            );
            return Ok(());
        }
        Subcommands::DocQa {
            file,
            query,
            max_bytes,
        } => {
            let raw = std::fs::read_to_string(&file)?;
            let sections = cognitive_tools::multimodal::parse_bounded_text_document(&raw, max_bytes)?;
            let ans = cognitive_tools::multimodal::answer_from_document_sections(&sections, &query);
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "file": file.display().to_string(),
                    "sections_parsed": sections.len(),
                    "query": query,
                    "abstained": ans.abstained,
                    "matched_sections": ans.matched_sections,
                }))?
            );
            return Ok(());
        }
        Subcommands::DocGenerate { format, spec, out } => {
            let spec_val: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&spec)?)?;
            let rendered = match format.as_str() {
                "markdown" | "md" => {
                    let title = spec_val["title"]
                        .as_str()
                        .ok_or_else(|| anyhow!("markdown spec requires string 'title'"))?;
                    let sec_arr = spec_val["sections"]
                        .as_array()
                        .ok_or_else(|| anyhow!("markdown spec requires array 'sections'"))?;
                    let mut owned: Vec<(String, String)> = Vec::with_capacity(sec_arr.len());
                    for s in sec_arr {
                        owned.push((
                            s["heading"]
                                .as_str()
                                .ok_or_else(|| anyhow!("section requires 'heading'"))?
                                .to_string(),
                            s["body"]
                                .as_str()
                                .ok_or_else(|| anyhow!("section requires 'body'"))?
                                .to_string(),
                        ));
                    }
                    let refs: Vec<(&str, &str)> = owned
                        .iter()
                        .map(|(h, b)| (h.as_str(), b.as_str()))
                        .collect();
                    cognitive_tools::multimodal::generate_validated_markdown_report(title, &refs)?
                }
                "csv" => {
                    let hdr_arr = spec_val["headers"]
                        .as_array()
                        .ok_or_else(|| anyhow!("csv spec requires array 'headers'"))?;
                    let hdrs: Vec<String> = hdr_arr
                        .iter()
                        .map(|v| {
                            v.as_str()
                                .map(ToOwned::to_owned)
                                .ok_or_else(|| anyhow!("csv header must be string"))
                        })
                        .collect::<Result<Vec<_>>>()?;
                    let hdr_refs: Vec<&str> = hdrs.iter().map(String::as_str).collect();
                    let row_arr = spec_val["rows"]
                        .as_array()
                        .ok_or_else(|| anyhow!("csv spec requires array 'rows'"))?;
                    let rows: Vec<Vec<String>> = row_arr
                        .iter()
                        .map(|r| {
                            r.as_array()
                                .ok_or_else(|| anyhow!("csv row must be array"))?
                                .iter()
                                .map(|c| {
                                    c.as_str()
                                        .map(ToOwned::to_owned)
                                        .ok_or_else(|| anyhow!("csv cell must be string"))
                                })
                                .collect::<Result<Vec<_>>>()
                        })
                        .collect::<Result<Vec<_>>>()?;
                    cognitive_tools::multimodal::generate_validated_csv(&hdr_refs, &rows)?
                }
                other => {
                    return Err(anyhow!(
                        "unsupported doc-generate format '{other}' (supported: markdown, csv)"
                    ));
                }
            };
            if let Some(parent) = out.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent)?;
                }
            }
            std::fs::write(&out, rendered.as_bytes())?;
            let digest = cognitive_contracts::sha256_hex(rendered.as_bytes());
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "format": format,
                    "path": out.display().to_string(),
                    "bytes": rendered.len(),
                    "sha256": digest,
                }))?
            );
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
