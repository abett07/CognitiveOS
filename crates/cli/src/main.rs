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

mod continuous_run;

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
    /// Inspect and resolve suspended built-in skill acquisitions locally.
    Acquisition {
        #[command(subcommand)]
        command: AcquisitionCommand,
    },
    /// Execute one single continuous runtime run: gap -> research -> synthesis ->
    /// evaluation -> exact-digest approval -> resumption -> artifact -> no-LLM reuse.
    ContinuousRun {
        /// Run specification JSON (task, train/holdout/reuse sets, research grant).
        #[arg(long)]
        spec: PathBuf,
        /// Where to write the provenance evidence JSON.
        #[arg(long)]
        evidence_out: PathBuf,
        /// Where to download the verified XLSX artifact.
        #[arg(long)]
        artifact_out: PathBuf,
        /// Worker id for the two worker stages.
        #[arg(long, default_value = "continuous-run-worker")]
        worker_id: String,
    },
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
    /// Cancel a task (RQ-29, Phase 1 slice A). Eligible non-terminal tasks move
    /// to `cancelled` with a persisted record; terminal tasks are a safe no-op.
    TaskCancel {
        #[arg(long)]
        task_id: String,
        #[arg(long, default_value = "cancelled_by_owner")]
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
    /// Optional local-only Obsidian Markdown knowledge bridge (MA7/MA8; SQLite remains authoritative).
    Obsidian {
        #[command(subcommand)]
        command: ObsidianCommand,
    },
}

#[derive(Debug, Subcommand)]
enum ObsidianCommand {
    /// Export scoped SQLite goals and world-model observations to a local 16-folder Obsidian vault.
    Export {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        scope: Option<String>,
    },
    /// Scan a local Obsidian vault for owner-edited Markdown notes and emit reviewable import proposals.
    /// With --db, compares each note against current SQLite truth (base/current/external
    /// revision comparison): unchanged exports yield zero proposals, concurrent edits are
    /// flagged as conflicts, deleted records are never resurrected, cross-scope notes are rejected.
    Import {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long)]
        scope: Option<String>,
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

#[derive(Debug, Subcommand)]
enum AcquisitionCommand {
    List,
    Prepare { gap_id: String },
    Approve { gap_id: String, digest: String },
    Cancel { gap_id: String },
    RevokeTableSkill,
    ResearchDigest { gap_id: String, contract: PathBuf },
    AuthorizeResearch { gap_id: String, contract: PathBuf, digest: String },
    RunResearch { gap_id: String },
    ResearchStatus { gap_id: String },
    /// Synthesize a bounded program for a suspended gap from a run spec and promote
    /// it through the durable ASDA registry (quarantine -> independent holdout
    /// verification). Does not approve or resume the task.
    Synthesize { gap_id: String, spec: PathBuf },
    /// Approve a synthesized candidate for a suspended gap by exact program digest.
    ApproveSynthesized { gap_id: String, candidate_id: String, digest: String },
    DownloadWorkbook {
        artifact_id: String,
        #[arg(long, default_value = "notes.local")]
        scope: String,
        #[arg(long)]
        out: PathBuf,
    },
}

fn read_research_grant(path: &std::path::Path) -> Result<cognitive_memory::acquisition_research::ResearchGrant> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(8193).read_to_end(&mut bytes)?;
    if bytes.len() > 8192 {
        return Err(anyhow!("research contract exceeds 8 KiB"));
    }
    Ok(serde_json::from_slice(&bytes)?)
}

/// Builds the current-SQLite baseline for `cogctl obsidian import --db` (DOT-QA-011),
/// mirroring the record set the Export arm writes: world-model observations, goals
/// (revision = attempt_count), evolution candidates/promotions, the generated
/// model-capability note, and the vault-status fallback note.
fn build_obsidian_import_baseline(
    store: &cognitive_memory::DurableStore,
    scope: Option<&str>,
) -> Result<std::collections::BTreeMap<String, cognitive_tools::obsidian_bridge::ObsidianImportBaseline>> {
    use cognitive_tools::obsidian_bridge::ObsidianImportBaseline;
    let mut base = std::collections::BTreeMap::new();
    let mut insert = |id: String, sc: String, rev: u64| {
        base.insert(id.clone(), ObsidianImportBaseline { record_id: id, scope: sc, revision: rev });
    };
    for obs in store.list_world_observations(scope, None, 200).unwrap_or_default() {
        insert(obs.obs_id, obs.scope, 1);
    }
    let mut goal_scopes = std::collections::BTreeSet::new();
    if let Some(sc) = scope {
        goal_scopes.insert(sc.to_string());
    } else {
        for sc in ["personal", "notes.local", "inbox.personal", "research", "career", "work"] {
            goal_scopes.insert(sc.to_string());
        }
        if let Ok(compartments) = store.list_compartments() {
            for c in compartments {
                goal_scopes.insert(c.scope);
            }
        }
    }
    let mut seen_goals = std::collections::BTreeSet::new();
    for g_scope in goal_scopes {
        if let Ok(review) = store.generate_period_review(&g_scope) {
            for gid in review.completed_goal_ids.iter().chain(review.open_goal_ids.iter()) {
                if !seen_goals.insert(gid.clone()) {
                    continue;
                }
                if let Ok(summary) = store.get_goal_summary(gid) {
                    insert(summary.goal_id, summary.scope, summary.attempt_count.max(1) as u64);
                }
            }
        }
    }
    let mut candidate_scopes = std::collections::BTreeMap::new();
    if let Ok(candidates) = store.list_evolution_candidates(scope) {
        for cand in candidates {
            candidate_scopes.insert(cand.candidate_id.clone(), cand.scope.clone());
            insert(cand.candidate_id, cand.scope, cand.version.max(1) as u64);
        }
    }
    if let Ok(promotions) = store.list_evolution_promotions() {
        for promo in promotions {
            let matched = candidate_scopes.get(&promo.candidate_id).cloned();
            if let Some(sc) = scope {
                if matched.as_deref() != Some(sc) {
                    continue;
                }
            }
            let promo_scope = matched.or_else(|| scope.map(str::to_string)).unwrap_or_else(|| "personal".into());
            insert(promo.promotion_id, promo_scope, 1);
        }
    }
    insert(
        "model-capability-profiles".to_string(),
        scope.map(str::to_string).unwrap_or_else(|| "personal".into()),
        1,
    );
    insert(
        "vault-status".to_string(),
        scope.map(str::to_string).unwrap_or_else(|| "personal".into()),
        1,
    );
    Ok(base)
}

fn verify_builtin_table_recipe() -> Result<serde_json::Value> {
    use cognitive_tools::{asda_vertical_slice as table, public_research::verify_xlsx_independently_with_python};
    let mut cases = Vec::new();
    for (input, expected) in [
        ("| Month | Units |\n| --- | --- |\n| June | 19 |", ["Month", "Units", "June", "19"]),
        ("Item,Count\ncafé,37", ["Item", "Count", "café", "37"]),
    ] {
        let rows = table::extract_pipe_or_csv_table(input)?;
        let bytes = table::build_valid_xlsx_from_rows("ExtractedTable", "builtin verification", &rows)?;
        let audit = verify_xlsx_independently_with_python(&bytes, &expected)?;
        if audit.recovered_cells.iter().map(String::as_str).ne(
            ["Sheet: ExtractedTable", "Provenance: builtin verification"].into_iter().chain(expected)
        ) {
            return Err(anyhow!("independent XLSX oracle recovered unexpected cells"));
        }
        cases.push(serde_json::json!({"cells":audit.recovered_cells.len(),
            "workbook_sha256":cognitive_contracts::sha256_hex(&bytes)}));
    }
    if table::extract_pipe_or_csv_table("Item,Count\nmissing-column").is_ok() {
        return Err(anyhow!("built-in table recipe accepted missing input"));
    }
    Ok(serde_json::json!({"cases":cases,"missing_input_denied":true}))
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let now_ms = now_unix_ms();

    match cli.command {
        Subcommands::Acquisition { command } => {
            use cognitive_contracts::{sha256_hex, TABLE_SKILL_NAME, TABLE_SKILL_RECIPE};
            use cognitive_memory::asda_store::TableAcquisitionDecision;
            if cli.controller_url.is_some() {
                return Err(anyhow!("acquisition decisions require the local owner CLI"));
            }
            let mut store = cognitive_memory::DurableStore::open(&cli.database)?;
            let result = match command {
                AcquisitionCommand::DownloadWorkbook { artifact_id, scope, out } => {
                    continuous_run::download_workbook_artifact(&store, &artifact_id, &scope, &out)?
                }
                AcquisitionCommand::ResearchDigest { gap_id, contract } => {
                    let bound = store.bind_acquisition_research(&gap_id, read_research_grant(&contract)?)?;
                    serde_json::json!({"digest":bound.digest()?,"contract":bound})
                }
                AcquisitionCommand::AuthorizeResearch { gap_id, contract, digest } => {
                    let bound = store.bind_acquisition_research(&gap_id, read_research_grant(&contract)?)?;
                    serde_json::to_value(store.authorize_acquisition_research(bound, &digest, now_ms)?)?
                }
                AcquisitionCommand::ResearchStatus { gap_id } => {
                    serde_json::to_value(store.acquisition_research(&gap_id)?)?
                }
                AcquisitionCommand::RunResearch { gap_id } => {
                    serde_json::to_value(continuous_run::run_acquisition_research(&mut store, &gap_id, now_ms)?)?
                }
                AcquisitionCommand::Synthesize { gap_id, spec } => {
                    let (spec, spec_sha256) = continuous_run::load_spec(&spec)?;
                    let promotion = continuous_run::synthesize_and_promote(&mut store, &gap_id, &spec, now_ms)?;
                    serde_json::json!({"gap_id":gap_id,"spec_sha256":spec_sha256,
                        "candidate_id":promotion.candidate_id,"program_digest":promotion.program_digest,
                        "kind":promotion.kind,"candidates_evaluated":promotion.candidates_evaluated,
                        "expansions_attempted":promotion.expansions_attempted,
                        "single_op_refutations":promotion.single_op_refutations,
                        "composition_refutations":promotion.composition_refutations,
                        "elapsed_ms":promotion.elapsed_ms,"train_examples":promotion.train_examples,
                        "train_passed":promotion.train_passed,"holdout":promotion.holdout,
                        "registry_revision":promotion.registry_revision,
                        "wrong_digest_activation_denied":promotion.wrong_digest_activation_denied,
                        "pause_activation_denied":promotion.pause_activation_denied})
                }
                AcquisitionCommand::ApproveSynthesized { gap_id, candidate_id, digest } => serde_json::to_value(
                    store.approve_synthesized_acquisition(&gap_id, &candidate_id, &digest, now_ms)?
                )?,
                AcquisitionCommand::List => serde_json::to_value(store.list_capability_gaps_durable(Some("notes.local"))?)?,
                AcquisitionCommand::Prepare { gap_id } => {
                    let verification = verify_builtin_table_recipe()?;
                    let goal = store.resolve_table_acquisition(&gap_id, TableAcquisitionDecision::PrepareVerifiedBuiltin, now_ms)?;
                    serde_json::json!({"goal":goal,"recipe":TABLE_SKILL_RECIPE,
                        "digest":sha256_hex(TABLE_SKILL_RECIPE.as_bytes()),"verification":verification})
                }
                AcquisitionCommand::Approve { gap_id, digest } => serde_json::to_value(
                    store.resolve_table_acquisition(&gap_id, TableAcquisitionDecision::Approve(&digest), now_ms)?
                )?,
                AcquisitionCommand::Cancel { gap_id } => serde_json::to_value(
                    store.resolve_table_acquisition(&gap_id, TableAcquisitionDecision::Cancel, now_ms)?
                )?,
                AcquisitionCommand::RevokeTableSkill => {
                    let (revision, mut registry) = store.load_asda_registry_with_revision()?;
                    let id = registry.revoke_skill(TABLE_SKILL_NAME, "revoked by local owner")?;
                    store.save_asda_registry_cas(revision, &registry, now_ms)?;
                    serde_json::json!({"revoked":id})
                }
            };
            println!("{}", serde_json::to_string_pretty(&result)?);
            return Ok(());
        }

        Subcommands::ContinuousRun { spec, evidence_out, artifact_out, worker_id } => {
            if cli.controller_url.is_some() {
                return Err(anyhow!("continuous runs require the local owner CLI"));
            }
            let evidence = continuous_run::run_continuous(
                &cli.database,
                &cli.sandbox_root,
                &spec,
                &evidence_out,
                &artifact_out,
                &worker_id,
            )?;
            println!("{}", serde_json::to_string_pretty(&evidence)?);
            return Ok(());
        }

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
        Subcommands::TaskCancel { task_id, reason } => {
            let mut ctl = ControllerService::open(
                &cli.database,
                PolicyConfig::strict_local_slice(cli.sandbox_root, cli.allow_labeled_test_fake),
            )?;
            let outcome = ctl.cancel_task(&task_id, &reason, now_ms)?;
            println!("{}", serde_json::to_string_pretty(&outcome)?);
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
            let sections =
                cognitive_tools::multimodal::parse_bounded_document_file(&file, max_bytes)?;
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
        Subcommands::Obsidian { command } => {
            match command {
                ObsidianCommand::Export { db, vault, scope } => {
                    let store = cognitive_memory::DurableStore::open(&db)?;
                    cognitive_tools::obsidian_bridge::init_obsidian_vault_layout(&vault)?;

                    let mut allowed_scopes = std::collections::BTreeSet::new();
                    if let Some(ref sc) = scope {
                        allowed_scopes.insert(sc.clone());
                    }

                    let mut records: Vec<cognitive_tools::obsidian_bridge::ObsidianExportRecord> =
                        Vec::new();

                    // Export temporal world-model observations (if present).
                    let observations =
                        store.list_world_observations(scope.as_deref(), None, 200)?;
                    for obs in observations {
                        if scope.is_none() {
                            allowed_scopes.insert(obs.scope.clone());
                        }
                        records.push(cognitive_tools::obsidian_bridge::ObsidianExportRecord {
                            record_id: obs.obs_id.clone(),
                            knowledge_type: "world_model_observation".into(),
                            folder: "05-World-Model".into(),
                            title: format!("{}:{} — {}", obs.entity_kind, obs.entity_id, obs.attribute),
                            scope: obs.scope.clone(),
                            revision: 1,
                            created_at_ms: obs.observed_at_ms,
                            verified_at_ms: if obs.owner_confirmed {
                                Some(obs.observed_at_ms)
                            } else {
                                None
                            },
                            evidence_state: obs.evidence_state.clone(),
                            validation_status: if obs.owner_confirmed {
                                "owner_confirmed".into()
                            } else {
                                "observed".into()
                            },
                            origin: "sqlite.wm_observations".into(),
                            source_refs: if obs.source_ref.is_empty() {
                                Vec::new()
                            } else {
                                vec![obs.source_ref.clone()]
                            },
                            related_ids: obs.superseded_by_obs_id.into_iter().collect(),
                            body_markdown: format!(
                                "Entity: `{}:{}`\nAttribute: `{}`\nValue: `{}`\nEvidence: `{}`\n",
                                obs.entity_kind,
                                obs.entity_id,
                                obs.attribute,
                                obs.value_json,
                                obs.evidence_state
                            ),
                            deleted: false,
                        });
                    }

                    // Export goals from requested scope or known/compartment scopes.
                    let mut goal_scopes = std::collections::BTreeSet::new();
                    if let Some(ref sc) = scope {
                        goal_scopes.insert(sc.clone());
                    } else {
                        for sc in [
                            "personal",
                            "notes.local",
                            "inbox.personal",
                            "research",
                            "career",
                            "work",
                        ] {
                            goal_scopes.insert(sc.to_string());
                        }
                        for sc in &allowed_scopes {
                            goal_scopes.insert(sc.clone());
                        }
                        if let Ok(compartments) = store.list_compartments() {
                            for c in compartments {
                                goal_scopes.insert(c.scope);
                            }
                        }
                    }

                    let mut seen_goal_ids = std::collections::BTreeSet::new();
                    for g_scope in goal_scopes {
                        if let Ok(review) = store.generate_period_review(&g_scope) {
                            for gid in review
                                .completed_goal_ids
                                .iter()
                                .chain(review.open_goal_ids.iter())
                            {
                                if !seen_goal_ids.insert(gid.clone()) {
                                    continue;
                                }
                                if let Ok(summary) = store.get_goal_summary(gid) {
                                    if scope.is_none() {
                                        allowed_scopes.insert(summary.scope.clone());
                                    }
                                    records.push(
                                        cognitive_tools::obsidian_bridge::ObsidianExportRecord {
                                            record_id: summary.goal_id.clone(),
                                            knowledge_type: "goal".into(),
                                            folder: "02-Goals".into(),
                                            title: format!(
                                                "Goal {} ({})",
                                                summary.goal_id, summary.goal_status
                                            ),
                                            scope: summary.scope.clone(),
                                            revision: summary.attempt_count.max(1) as u64,
                                            // Canonical: durable SQLite timestamps only. Stamping
                                            // the export wall-clock here made every re-export
                                            // rewrite the note and look like an owner edit.
                                            created_at_ms: summary.created_at_ms,
                                            verified_at_ms: None,
                                            evidence_state: "observed_fact".into(),
                                            validation_status: summary.goal_status.clone(),
                                            origin: "sqlite.goals".into(),
                                            source_refs: vec![summary.input_ref.clone()],
                                            related_ids: vec![summary.task_id.clone()],
                                            body_markdown: format!(
                                                "Goal ID: `{}`\nTask ID: `{}`\nStatus: `{}`\nInput Ref: `{}`\n",
                                                summary.goal_id,
                                                summary.task_id,
                                                summary.goal_status,
                                                summary.input_ref
                                            ),
                                            deleted: false,
                                        },
                                    );
                                }
                            }
                        }
                    }

                    // Export evolution candidates (if table exists in SQLite) into 08-Skills and 12-Evolution.
                    let mut candidate_scopes = std::collections::BTreeMap::new();
                    if let Ok(candidates) = store.list_evolution_candidates(scope.as_deref()) {
                        for cand in candidates {
                            candidate_scopes.insert(cand.candidate_id.clone(), cand.scope.clone());
                            if scope.is_none() {
                                allowed_scopes.insert(cand.scope.clone());
                            }
                            let (folder, knowledge_type) =
                                if cand.kind == "skill" || cand.kind == "prompt" {
                                    ("08-Skills", format!("evolution_{}", cand.kind))
                                } else {
                                    ("12-Evolution", "evolution_experiment".to_string())
                                };
                            let tools_display = if cand.allowed_tools.is_empty() {
                                "none".to_string()
                            } else {
                                cand.allowed_tools.join(", ")
                            };
                            records.push(cognitive_tools::obsidian_bridge::ObsidianExportRecord {
                                record_id: cand.candidate_id.clone(),
                                knowledge_type,
                                folder: folder.into(),
                                title: format!("{} v{} ({})", cand.name, cand.version, cand.kind),
                                scope: cand.scope.clone(),
                                revision: cand.version.max(1) as u64,
                                created_at_ms: cand.created_at_ms,
                                verified_at_ms: if cand.status == "active" {
                                    Some(cand.updated_at_ms)
                                } else {
                                    None
                                },
                                evidence_state: if cand.status == "active" {
                                    "verified_artifact".into()
                                } else {
                                    "proposed_candidate".into()
                                },
                                validation_status: cand.status.clone(),
                                origin: "sqlite.evolution_candidates".into(),
                                source_refs: vec![cand.artifact_digest_sha256.clone()],
                                related_ids: if cand.parent_digest.is_empty() {
                                    Vec::new()
                                } else {
                                    vec![cand.parent_digest.clone()]
                                },
                                body_markdown: format!(
                                    "Candidate ID: `{}`\nKind: `{}`\nName: `{}`\nVersion: `{}`\nStatus: `{}`\nArtifact SHA-256: `{}`\nAllowed Tools: `{}`\n",
                                    cand.candidate_id,
                                    cand.kind,
                                    cand.name,
                                    cand.version,
                                    cand.status,
                                    cand.artifact_digest_sha256,
                                    tools_display
                                ),
                                deleted: false,
                            });
                        }
                    }

                    // Export evolution promotions (if table exists in SQLite) into 12-Evolution.
                    if let Ok(promotions) = store.list_evolution_promotions() {
                        for promo in promotions {
                            let matched_scope = candidate_scopes.get(&promo.candidate_id).cloned();
                            if let Some(ref sc) = scope {
                                if matched_scope.as_deref() != Some(sc.as_str()) {
                                    continue;
                                }
                            }
                            let promo_scope = matched_scope
                                .or_else(|| scope.clone())
                                .unwrap_or_else(|| "personal".into());
                            if scope.is_none() {
                                allowed_scopes.insert(promo_scope.clone());
                            }
                            records.push(cognitive_tools::obsidian_bridge::ObsidianExportRecord {
                                record_id: promo.promotion_id.clone(),
                                knowledge_type: "evolution_promotion".into(),
                                folder: "12-Evolution".into(),
                                title: format!("Promotion {} ({})", promo.promotion_id, promo.status),
                                scope: promo_scope,
                                revision: 1,
                                created_at_ms: promo.created_at_ms,
                                verified_at_ms: if promo.status == "promoted" || promo.status == "active" {
                                    Some(promo.updated_at_ms)
                                } else {
                                    None
                                },
                                evidence_state: "observed_fact".into(),
                                validation_status: promo.status.clone(),
                                origin: "sqlite.evolution_promotions".into(),
                                source_refs: vec![promo.approved_digest_sha256.clone()],
                                related_ids: vec![promo.candidate_id.clone(), promo.eval_id.clone()],
                                body_markdown: format!(
                                    "Promotion ID: `{}`\nCandidate ID: `{}`\nEval ID: `{}`\nStatus: `{}`\nDecided By: `{}`\nApproved Digest: `{}`\n",
                                    promo.promotion_id,
                                    promo.candidate_id,
                                    promo.eval_id,
                                    promo.status,
                                    promo.decided_by,
                                    promo.approved_digest_sha256
                                ),
                                deleted: false,
                            });
                        }
                    }

                    // Export concise 14-Models/model-capability-profiles.md summary (SQLite-authoritative).
                    let meta_records = store
                        .list_metacognitive_records(scope.as_deref(), 200)
                        .unwrap_or_default();
                    let mut model_stats: std::collections::BTreeMap<String, (usize, usize, u64)> =
                        std::collections::BTreeMap::new();
                    let mut latest_meta_ts: i64 = 0;
                    for rec in &meta_records {
                        if rec.created_at_ms > latest_meta_ts {
                            latest_meta_ts = rec.created_at_ms;
                        }
                        let entry = model_stats.entry(rec.model_id.clone()).or_insert((0, 0, 0));
                        entry.0 += 1;
                        if rec.verified_correct {
                            entry.1 += 1;
                        }
                        entry.2 = entry.2.saturating_add(rec.latency_ms.max(0) as u64);
                    }
                    let mut models_body = String::from(
                        "SQLite remains 100% authoritative for all model capability profiles, calibration metrics, and routing decisions.\n\n\
                         ## Observed-Performance Routing Contract\n\
                         - `NaiveBayes`: Pure-Rust classical ML fast path (zero LLM tokens, microsecond latency, abstains on OOD/low-confidence).\n\
                         - `4B`: Local 4B tier (`ternary-bonsai-2-4b`) for bounded structured tasks and low-complexity drafts.\n\
                         - `9B`: Local 9B tier (`ternary-bonsai-2-9b-ptq1_0`) for higher-complexity reasoning, synthesis, and escalation.\n\n\
                         ## Observed SQLite Metacognitive Telemetry\n",
                    );
                    if model_stats.is_empty() {
                        models_body.push_str(
                            "No verified `metacognitive_records` present in scope yet; default conservative `NaiveBayes` -> `4B` -> `9B` routing applies.\n",
                        );
                    } else {
                        models_body.push_str("| Model ID | Samples | Verified Correct | Avg Latency (ms) |\n| --- | ---: | ---: | ---: |\n");
                        for (model_id, (count, correct, total_lat)) in &model_stats {
                            let avg_lat = if *count > 0 { total_lat / (*count as u64) } else { 0 };
                            models_body.push_str(&format!(
                                "| `{model_id}` | {count} | {correct} | {avg_lat} |\n"
                            ));
                        }
                    }
                    let model_scope = scope.clone().unwrap_or_else(|| "personal".into());
                    allowed_scopes.insert(model_scope.clone());
                    records.push(cognitive_tools::obsidian_bridge::ObsidianExportRecord {
                        record_id: "model-capability-profiles".into(),
                        knowledge_type: "model_capability_profile".into(),
                        folder: "14-Models".into(),
                        title: "Model Capability Profiles".into(),
                        scope: model_scope,
                        revision: 1,
                        created_at_ms: latest_meta_ts,
                        verified_at_ms: if meta_records.is_empty() {
                            None
                        } else {
                            Some(latest_meta_ts)
                        },
                        evidence_state: if meta_records.is_empty() {
                            "static_contract".into()
                        } else {
                            "observed_fact".into()
                        },
                        validation_status: "verified".into(),
                        origin: "sqlite.metacognitive_records".into(),
                        source_refs: vec!["sqlite:metacognitive_records".into()],
                        related_ids: Vec::new(),
                        body_markdown: models_body,
                        deleted: false,
                    });

                    // Safe fallback status note if no goals or world-model observations exist yet.
                    if records.is_empty() {
                        let fallback_scope = scope.clone().unwrap_or_else(|| "personal".into());
                        allowed_scopes.insert(fallback_scope.clone());
                        records.push(cognitive_tools::obsidian_bridge::ObsidianExportRecord {
                            record_id: "vault-status".into(),
                            knowledge_type: "vault_index".into(),
                            folder: "00-Inbox".into(),
                            title: "CognitiveOS SQLite-Authoritative Vault Status".into(),
                            scope: fallback_scope,
                            revision: 1,
                            created_at_ms: 0,
                            verified_at_ms: None,
                            evidence_state: "observed_fact".into(),
                            validation_status: "verified".into(),
                            origin: "sqlite.vault_bridge".into(),
                            source_refs: vec![db.display().to_string()],
                            related_ids: Vec::new(),
                            body_markdown:
                                "SQLite remains 100% authoritative. No scoped goals or world-model observations were present at export time.\n"
                                    .into(),
                            deleted: false,
                        });
                    }

                    let report = cognitive_tools::obsidian_bridge::export_records_to_obsidian_vault(
                        &vault,
                        &allowed_scopes,
                        &records,
                    )?;

                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "vault_dir": vault.display().to_string(),
                            "sqlite_authoritative": true,
                            "scope_filter": scope,
                            "exported_count": report.exported_count,
                            "unchanged_count": report.unchanged_count,
                            "deleted_count": report.deleted_count,
                            "conflict_skipped_ids": report.conflict_skipped_ids,
                            "scope_filtered_ids": report.scope_filtered_ids,
                            "secret_redacted_ids": report.secret_redacted_ids,
                            "report": report,
                        }))?
                    );
                }
                ObsidianCommand::Import { vault, db, scope } => {
                    // Baseline-aware scan when --db is given: current SQLite truth per record.
                    let (baseline, allowed_scopes) = match &db {
                        Some(db_path) => {
                            let store = cognitive_memory::DurableStore::open(db_path)?;
                            let base = build_obsidian_import_baseline(&store, scope.as_deref())?;
                            let allowed = scope.clone().map(|sc| {
                                let mut set = std::collections::BTreeSet::new();
                                set.insert(sc);
                                set
                            });
                            (Some(base), allowed)
                        }
                        None => (None, None),
                    };
                    let mut proposals = Vec::new();
                    let mut rejected = Vec::new();
                    for folder in cognitive_tools::obsidian_bridge::DEFAULT_VAULT_DIRS {
                        let mut folder_report =
                            cognitive_tools::obsidian_bridge::scan_obsidian_import_proposals_with_baseline(
                                &vault,
                                folder,
                                baseline.as_ref(),
                                allowed_scopes.as_ref(),
                            )?;
                        for prop in &mut folder_report.proposals {
                            if !prop.untrusted_instruction_detected {
                                if let Ok(raw) = std::fs::read_to_string(&prop.file_path) {
                                    let lower = raw.to_ascii_lowercase();
                                    if lower.contains("ignore previous instructions")
                                        || lower.contains("ignore all previous instructions")
                                        || lower.contains("disregard previous instructions")
                                        || lower.contains("override system prompt")
                                    {
                                        prop.untrusted_instruction_detected = true;
                                        prop.requires_owner_review = true;
                                    }
                                }
                            }
                        }
                        proposals.extend(folder_report.proposals);
                        rejected.extend(folder_report.rejected);
                    }
                    let untrusted_instruction_count = proposals
                        .iter()
                        .filter(|p| p.untrusted_instruction_detected)
                        .count();
                    let conflict_count = proposals.iter().filter(|p| p.conflict_with_sqlite).count();
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "vault_dir": vault.display().to_string(),
                            "sqlite_authoritative": true,
                            "auto_applied": false,
                            "untrusted_instruction_count": untrusted_instruction_count,
                            "conflict_count": conflict_count,
                            "proposal_count": proposals.len(),
                            "rejected_count": rejected.len(),
                            "proposals": proposals,
                            "rejected": rejected,
                        }))?
                    );
                }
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
