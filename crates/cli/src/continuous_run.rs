//! Single continuous runtime execution (P2): an unfamiliar table task runs through
//! the system's ordinary execution path in one unbroken chain, with the same
//! originating goal and persistent provenance throughout:
//!
//! ```text
//! submit table task -> capability-gap detection -> durable external research
//!   (digest-bound ResearchGrant, pinned-IP Rust HTTPS boundary, real retrieval)
//!   -> source-grounded bounded synthesis -> protected holdout evaluation
//!   -> exact-digest approval -> original-goal resumption -> verified XLSX artifact
//!   -> no-LLM reuse on unseen inputs
//! ```
//!
//! Every stage uses the production entry points an owner would use by hand
//! (`submit-note`, the `cognitive-worker` binary, `acquisition research-*`,
//! `acquisition synthesize`, `acquisition approve-synthesized`,
//! `acquisition download-workbook`); this module only sequences them and records
//! the provenance. It is not a test harness: state lives in the durable store,
//! the artifact is published through the ordinary completion path, and the
//! synthesized program is executed only as digest-bound data from the durable
//! ASDA registry. No LLM inference is involved anywhere in the run
//! (worker runs with `--no-llm`; synthesis and reuse are pure functions).

use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Result};
use cognitive_cognition::bounded_synthesis::{
    apply_program, program_from_digest_bound_json, synthesize, verify_holdout, Counterexample,
    Example, HoldoutReport, SynthesisKind, SynthesisReport, SynthesisRequest, Table, TransformOp,
};
use cognitive_cognition::skill_acquisition::{
    scan_untrusted_research_content, CandidateAssessment, SkillLifecycleState,
};
use cognitive_contracts::{
    sha256_hex, SYNTH_TABLE_CAPABILITY, SYNTH_TABLE_CANDIDATE_ID, SYNTH_TABLE_VERSION,
};
use cognitive_memory::acquisition_research::{ResearchEvidence, ResearchGrant, ResearchRun};
use cognitive_memory::DurableStore;
use cognitive_tools::public_research::{
    fetch_public_https_pinned, verify_xlsx_independently_with_python,
};
use serde::{Deserialize, Serialize};

pub fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Peak resident set size (KiB) from /proc/self/status, Linux-only.
pub fn peak_rss_kib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            return rest.trim().split_whitespace().next()?.parse().ok();
        }
    }
    None
}

// --- Run specification ------------------------------------------------------

/// The authorized primary source for the durable research step, without the
/// expiry (the runner fills `expires_at_ms` from the live clock at authorize time).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecResearchGrant {
    pub url: String,
    pub destination: String,
    pub question: String,
    pub expected_passage: String,
    pub max_requests: u32,
    pub max_response_bytes: usize,
    pub max_elapsed_ms: i64,
    pub token_budget: u32,
    pub retry_limit: u32,
    pub stop_condition: String,
    pub policy_revision: u32,
}

impl SpecResearchGrant {
    pub fn to_grant(&self, expires_at_ms: i64) -> ResearchGrant {
        ResearchGrant {
            url: self.url.clone(),
            destination: self.destination.clone(),
            question: self.question.clone(),
            expected_passage: self.expected_passage.clone(),
            max_requests: self.max_requests,
            max_response_bytes: self.max_response_bytes,
            max_elapsed_ms: self.max_elapsed_ms,
            token_budget: self.token_budget,
            retry_limit: self.retry_limit,
            expires_at_ms,
            stop_condition: self.stop_condition.clone(),
            policy_revision: self.policy_revision,
        }
    }
}

/// One unseen reuse input. `expect_abstain` marks inputs the program must refuse
/// (ambiguous transformations) instead of guessing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReuseCase {
    pub label: String,
    pub input: Table,
    pub expected: Table,
    pub expect_abstain: bool,
}

/// The task definition for one continuous run: the originating table, the
/// operator-demonstrated train examples, the grounded op library, the protected
/// holdout set (never shown to the search), fresh reuse inputs, and the research
/// grant. The spec is the FlashFill-style demonstration the synthesis learns from;
/// the system never invents expected outputs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContinuousRunSpec {
    pub run_label: String,
    pub request_id: String,
    pub capability_name: String,
    pub candidate_id: String,
    pub version: String,
    pub note_directive: String,
    pub raw_table: String,
    pub expected_normalized_table: Table,
    pub train: Vec<Example>,
    pub grounded_ops: Vec<TransformOp>,
    pub holdout: Vec<Example>,
    pub expected_holdout_passed: usize,
    pub expected_holdout_abstained: usize,
    pub reuse: Vec<ReuseCase>,
    pub research_grant: SpecResearchGrant,
    pub research_grant_ttl_ms: i64,
}

/// Load and validate a run spec. Returns the spec and its SHA-256 (provenance anchor).
pub fn load_spec(path: &Path) -> Result<(ContinuousRunSpec, String)> {
    let bytes = std::fs::read(path)?;
    if bytes.len() > 65_536 {
        return Err(anyhow!("continuous-run spec exceeds 64 KiB"));
    }
    let spec_sha256 = sha256_hex(&bytes);
    let spec: ContinuousRunSpec = serde_json::from_slice(&bytes)?;
    if spec.capability_name != SYNTH_TABLE_CAPABILITY {
        return Err(anyhow!(
            "spec capability '{}' is not the synthesized normalizer '{}'",
            spec.capability_name, SYNTH_TABLE_CAPABILITY
        ));
    }
    if spec.version != SYNTH_TABLE_VERSION {
        return Err(anyhow!(
            "spec version '{}' is not '{}'",
            spec.version, SYNTH_TABLE_VERSION
        ));
    }
    if spec.candidate_id != SYNTH_TABLE_CANDIDATE_ID {
        return Err(anyhow!(
            "spec candidate_id '{}' is not '{}'",
            spec.candidate_id, SYNTH_TABLE_CANDIDATE_ID
        ));
    }
    if spec.candidate_id.is_empty()
        || !spec
            .candidate_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(anyhow!("spec candidate_id must be [A-Za-z0-9_-]+ (no dots)"));
    }
    if spec.note_directive != format!("normalize:{}", SYNTH_TABLE_CAPABILITY) {
        return Err(anyhow!("spec note_directive does not route to the synthesized normalizer"));
    }
    if spec.train.is_empty() || spec.holdout.is_empty() || spec.reuse.is_empty()
        || spec.grounded_ops.is_empty() || spec.raw_table.trim().is_empty()
        || spec.expected_normalized_table.is_empty()
    {
        return Err(anyhow!("spec is missing train, holdout, reuse, ops, or table data"));
    }
    if !(1..=600_000).contains(&spec.research_grant_ttl_ms) {
        return Err(anyhow!("spec research_grant_ttl_ms must be 1..=600000"));
    }
    Ok((spec, spec_sha256))
}

fn open_store(db: &Path) -> Result<DurableStore> {
    Ok(DurableStore::open(db)?)
}

// --- Shared stage helpers (also used by the standalone acquisition arms) ----

/// Run (or re-read, if already delivered) the authorized pinned-HTTPS research
/// for a suspended gap. Mirrors the `acquisition run-research` arm exactly.
pub fn run_acquisition_research(
    store: &mut DurableStore, gap_id: &str, now_ms: i64,
) -> Result<ResearchRun> {
    let current = store.acquisition_research(gap_id)?;
    if current.evidence.is_some() {
        return Ok(current);
    }
    let (run, timeout) = store.claim_acquisition_research(gap_id, now_ms)?;
    let grant = &run.contract.grant;
    let hosts = [grant.destination.clone()].into_iter().collect();
    let fetched = fetch_public_https_pinned(
        &grant.url, &hosts, grant.max_response_bytes, timeout,
    );
    let retrieved_at_ms = now_unix_ms();
    let evidence = fetched
        .as_ref()
        .ok()
        .filter(|doc| {
            sha256_hex(doc.body.as_bytes()) == doc.body_sha256
                && doc.body.contains(&grant.expected_passage)
        })
        .map(|doc| ResearchEvidence {
            url: doc.url.clone(),
            revision_sha256: doc.body_sha256.clone(),
            byte_len: doc.bytes_read,
            retrieved_at_ms,
            supporting_passage: grant.expected_passage.clone(),
        });
    let settled = store.finish_acquisition_research(gap_id, run.attempts, evidence, retrieved_at_ms)?;
    if let Err(error) = fetched {
        return Err(error.into());
    }
    Ok(settled)
}

/// Download a verified workbook artifact atomically. Mirrors the
/// `acquisition download-workbook` arm exactly.
pub fn download_workbook_artifact(
    store: &DurableStore, artifact_id: &str, scope: &str, out: &Path,
) -> Result<serde_json::Value> {
    use std::io::Write;
    let workbook = store.workspace_workbook(artifact_id, scope)?;
    let parent = out
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut staging = tempfile::NamedTempFile::new_in(parent)?;
    staging.write_all(&workbook.bytes()?)?;
    staging.as_file().sync_all()?;
    staging.persist_noclobber(out)?;
    std::fs::File::open(parent)?.sync_all()?;
    Ok(serde_json::json!({"artifact_id":artifact_id,"scope":scope,
        "mime_type":workbook.mime_type,"byte_len":workbook.byte_len,
        "sha256":workbook.sha256,"source_sha256":workbook.source_sha256,
        "skill_version":workbook.skill_version,"verifier":workbook.verifier,
        "verified_cells":workbook.verified_cells,"path":out}))
}

// --- Synthesis + promotion --------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct SynthesisPromotion {
    pub candidate_id: String,
    pub program_digest: String,
    pub program_json: String,
    pub kind: SynthesisKind,
    pub candidates_evaluated: u64,
    pub expansions_attempted: u64,
    pub single_op_refutations: u64,
    pub composition_refutations: Vec<Counterexample>,
    pub elapsed_ms: u64,
    pub train_examples: usize,
    pub train_passed: usize,
    pub holdout: HoldoutReport,
    pub registry_revision: u64,
    pub wrong_digest_activation_denied: bool,
    pub pause_activation_denied: bool,
}

/// Synthesize a bounded program for the spec's train examples, evaluate it on the
/// protected holdout set, and promote it through the real durable ASDA registry
/// path (quarantine -> independent holdout verification -> exact-digest activation
/// readiness). The search never receives the holdout set. Fails closed when the
/// task is not genuinely novel, when any holdout fails, or when the holdout
/// counts differ from the spec's expectations.
pub fn synthesize_and_promote(
    store: &mut DurableStore, gap_id: &str, spec: &ContinuousRunSpec, now_ms: i64,
) -> Result<SynthesisPromotion> {
    let gaps = store.list_capability_gaps_durable(Some("notes.local"))?;
    if !gaps.iter().any(|g| g.gap_id == gap_id) {
        return Err(anyhow!("synthesis refused: unknown gap '{gap_id}'"));
    }
    // Gap proof: the identity (predefined-recipe) case does not apply, and every
    // grounded single operation is refuted on the train set.
    if spec.train.iter().all(|ex| ex.input == ex.expected) {
        return Err(anyhow!("synthesis refused: identity satisfies the task (predefined recipe)"));
    }
    let mut single_op_refutations: u64 = 0;
    for op in &spec.grounded_ops {
        let program = cognitive_cognition::bounded_synthesis::Program { ops: vec![op.clone()] };
        let passes = spec.train.iter().all(|ex| {
            apply_program(&program, &ex.input)
                .map(|o| o.table == ex.expected)
                .unwrap_or(false)
        });
        if passes {
            return Err(anyhow!("synthesis refused: single op {op:?} satisfies the task"));
        }
        single_op_refutations += 1;
    }
    let report: SynthesisReport = synthesize(SynthesisRequest {
        train: spec.train.clone(),
        grounded_ops: spec.grounded_ops.clone(),
        max_depth: 8,
        beam_width: 48,
        max_candidates: 16_384,
    })?;
    if report.kind != SynthesisKind::Synthesized {
        return Err(anyhow!(
            "synthesis refused: task was not genuinely novel (kind={:?})",
            report.kind
        ));
    }
    if report.single_op_refutations != single_op_refutations {
        return Err(anyhow!("synthesis gap proof mismatch"));
    }
    let holdout = verify_holdout(&report.program, &spec.holdout)?;
    let holdout_ok = holdout.failed == 0
        && holdout.passed == spec.expected_holdout_passed
        && holdout.abstained == spec.expected_holdout_abstained;
    let program_json = serde_json::to_string(&report.program)?;
    let program_digest = report.program.digest()?;
    if program_digest != report.program_digest {
        return Err(anyhow!("synthesis program digest mismatch"));
    }
    let scan = scan_untrusted_research_content(&program_json);
    if scan.prompt_injection_detected || scan.dangerous_shell_detected {
        return Err(anyhow!("synthesis refused: program failed untrusted-content scan"));
    }
    let (revision, mut registry) = store.load_asda_registry_with_revision()?;
    let candidate = CandidateAssessment {
        candidate_id: spec.candidate_id.clone(),
        capability_name: spec.capability_name.clone(),
        version: spec.version.clone(),
        origin: "bounded_synthesis".into(),
        source_url: format!("continuous-run:{}", spec.run_label),
        requires_llm_at_runtime: false,
        arm64_compatible: true,
        x86_64_compatible: true,
        license: "Apache-2.0".into(),
        declared_permissions: vec!["fs.sandbox.write".into()],
        untrusted_scan: scan,
        independent_eval_passed: false,
        artifact_digest_sha256: program_digest.clone(),
        artifact_content_json: Some(program_json.clone()),
        state: SkillLifecycleState::Quarantined,
        rejection_reason: None,
    };
    let id = registry.quarantine_candidate(candidate)?;
    let holdout_note = format!(
        "protected holdout {} pass + {} abstention + {} fail",
        holdout.passed, holdout.abstained, holdout.failed
    );
    registry.record_independent_verification(&id, holdout_ok, &holdout_note)?;
    // Guards: wrong-digest and global-pause activation are both denied, and a
    // denial leaves the candidate untouched.
    let wrong_digest_activation_denied = registry
        .authorize_and_activate(&id, &"0".repeat(64), false)
        .is_err();
    let pause_activation_denied = registry
        .authorize_and_activate(&id, &program_digest, true)
        .is_err();
    if !wrong_digest_activation_denied || !pause_activation_denied {
        return Err(anyhow!("synthesis refused: activation guard did not deny"));
    }
    let new_revision = store.save_asda_registry_cas(revision, &registry, now_ms)?;
    if !holdout_ok {
        return Err(anyhow!(
            "synthesis holdout verification failed: passed={} failed={} abstained={} (expected {} pass + {} abstain)",
            holdout.passed, holdout.failed, holdout.abstained,
            spec.expected_holdout_passed, spec.expected_holdout_abstained
        ));
    }
    Ok(SynthesisPromotion {
        candidate_id: id,
        program_digest,
        program_json,
        kind: report.kind,
        candidates_evaluated: report.candidates_evaluated,
        expansions_attempted: report.expansions_attempted,
        single_op_refutations: report.single_op_refutations,
        composition_refutations: report.composition_refutations,
        elapsed_ms: report.elapsed_ms,
        train_examples: report.train_examples,
        train_passed: report.train_passed,
        holdout,
        registry_revision: new_revision,
        wrong_digest_activation_denied,
        pause_activation_denied,
    })
}

// --- Worker subprocess ------------------------------------------------------

fn worker_binary_path() -> Result<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("cognitive-worker");
            if sibling.is_file() {
                return Ok(sibling);
            }
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("cognitive-worker");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(anyhow!("cognitive-worker binary not found next to cogctl or on PATH"))
}

/// Run the real `cognitive-worker` binary once (single-shot, `--no-llm`) against
/// the same disposable database and sandbox root, and return its JSON summary.
/// A `null` outcome (no task claimed) is an error: every worker stage in the run
/// must claim the originating task.
pub fn spawn_worker_once(
    database: &Path, sandbox_root: &Path, worker_id: &str,
) -> Result<serde_json::Value> {
    let worker = worker_binary_path()?;
    let output = std::process::Command::new(worker)
        .arg("--database")
        .arg(database)
        .arg("--sandbox-root")
        .arg(sandbox_root)
        .arg("--worker-id")
        .arg(worker_id)
        .arg("--no-llm")
        .output()?;
    if !output.status.success() {
        return Err(anyhow!(
            "cognitive-worker exited {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
                .chars()
                .take(2000)
                .collect::<String>()
        ));
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    if value.is_null() {
        return Err(anyhow!("cognitive-worker claimed no task"));
    }
    Ok(value)
}

// --- The single continuous run ----------------------------------------------

/// Execute one single continuous run through the ordinary execution path and
/// return the full provenance evidence as JSON. Every stage asserts its own
/// postcondition before the next begins; any failure aborts the run with the
/// stage that failed, and the evidence is not written as complete.
#[allow(clippy::too_many_lines)]
pub fn run_continuous(
    db: &Path,
    sandbox_root: &Path,
    spec_path: &Path,
    evidence_out: &Path,
    artifact_out: &Path,
    worker_id: &str,
) -> Result<serde_json::Value> {
    let run_started = Instant::now();
    let mut stage_ms: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
    let rss_before = peak_rss_kib();

    let (spec, spec_sha256) = load_spec(spec_path)?;
    if let Some(parent) = evidence_out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if let Some(parent) = artifact_out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::create_dir_all(sandbox_root)?;
    if let Some(parent) = db.parent() {
        std::fs::create_dir_all(parent)?;
    }

    // Stage 1: submit the originating goal through the ordinary submit-note path.
    let stage = Instant::now();
    let note_path = sandbox_root.join("continuous-run-note.txt");
    let note = format!("asda:table_to_xlsx\n{}\n{}\n", spec.note_directive, spec.raw_table);
    std::fs::write(&note_path, &note)?;
    let submitted = cognitive_cli::execute_operator_command(
        db,
        sandbox_root,
        false,
        cognitive_cli::CliCommand::SubmitNote {
            request_id: spec.request_id.clone(),
            owner: "owner".into(),
            scope: "notes.local".into(),
            note_path: note_path.clone(),
        },
        now_unix_ms(),
    )?
    .ok_or_else(|| anyhow!("submit-note returned no goal summary"))?;
    let goal_id = submitted.goal_id.clone();
    let task_id = submitted.task_id.clone();
    let input_sha256 = submitted.input_sha256.clone();
    stage_ms.insert("submit_ms".into(), (stage.elapsed().as_millis() as u64).into());

    // Stage 2: capability-gap detection by the real worker binary (--no-llm).
    let stage = Instant::now();
    let gap_outcome = spawn_worker_once(db, sandbox_root, worker_id)?;
    if gap_outcome["goal_id"] != goal_id
        || gap_outcome["task_status"] != "blocked"
        || gap_outcome["status_reason"] != "acquisition_pending"
    {
        return Err(anyhow!(
            "gap detection failed: worker outcome was {gap_outcome}"
        ));
    }
    let gap_id = {
        let store = open_store(db)?;
        let gaps = store.list_capability_gaps_durable(Some("notes.local"))?;
        gaps
            .into_iter()
            .find(|g| g.originating_task_id == task_id)
            .map(|g| g.gap_id)
            .ok_or_else(|| anyhow!("no capability gap recorded for task '{task_id}'"))?
    };
    stage_ms.insert("gap_detection_ms".into(), (stage.elapsed().as_millis() as u64).into());

    // Stage 3: durable research authorization (digest-bound grant; wrong digest denied).
    let stage = Instant::now();
    let grant_digest = {
        let mut store = open_store(db)?;
        let grant = spec
            .research_grant
            .to_grant(now_unix_ms() + spec.research_grant_ttl_ms);
        let bound = store.bind_acquisition_research(&gap_id, grant)?;
        let digest = bound.digest()?;
        match store.authorize_acquisition_research(bound.clone(), &"0".repeat(64), now_unix_ms()) {
            Ok(_) => return Err(anyhow!("wrong research digest was accepted")),
            Err(error) => {
                if !error.to_string().contains("wrong research digest") {
                    return Err(anyhow!(
                        "wrong research digest denied with unexpected reason: {error}"
                    ));
                }
            }
        }
        let _run = store.authorize_acquisition_research(bound, &digest, now_unix_ms())?;
        digest
    };
    stage_ms.insert("research_authorize_ms".into(), (stage.elapsed().as_millis() as u64).into());

    // Stage 4: real retrieval through the pinned-IP Rust HTTPS boundary.
    let stage = Instant::now();
    let research = {
        let mut store = open_store(db)?;
        run_acquisition_research(&mut store, &gap_id, now_unix_ms())?
    };
    let research_evidence = research
        .evidence
        .clone()
        .ok_or_else(|| anyhow!("research produced no evidence"))?;
    if research_evidence.url != spec.research_grant.url
        || research_evidence.supporting_passage != spec.research_grant.expected_passage
    {
        return Err(anyhow!("research evidence does not match the authorized grant"));
    }
    stage_ms.insert("research_ms".into(), (stage.elapsed().as_millis() as u64).into());

    // Stage 5: source-grounded bounded synthesis + protected holdout evaluation
    // + promotion through the durable ASDA registry.
    let stage = Instant::now();
    let rss_before_synthesis = peak_rss_kib();
    let promotion = {
        let mut store = open_store(db)?;
        synthesize_and_promote(&mut store, &gap_id, &spec, now_unix_ms())?
    };
    let rss_after_synthesis = peak_rss_kib();
    stage_ms.insert("synthesis_ms".into(), (stage.elapsed().as_millis() as u64).into());

    // Stage 6: exact-digest approval (wrong digest denied first).
    let stage = Instant::now();
    let approved = {
        let mut store = open_store(db)?;
        match store.approve_synthesized_acquisition(
            &gap_id,
            &spec.candidate_id,
            &"0".repeat(64),
            now_unix_ms(),
        ) {
            Ok(_) => return Err(anyhow!("wrong approval digest was accepted")),
            Err(error) => {
                if !error.to_string().contains("digest mismatch") {
                    return Err(anyhow!(
                        "wrong approval digest denied with unexpected reason: {error}"
                    ));
                }
            }
        }
        store.approve_synthesized_acquisition(
            &gap_id,
            &spec.candidate_id,
            &promotion.program_digest,
            now_unix_ms(),
        )?
    };
    if serde_json::to_value(&approved)?["task_status"] != "queued" {
        return Err(anyhow!(
            "approval did not re-queue the task: {}",
            serde_json::to_value(&approved)?
        ));
    }
    stage_ms.insert("approval_ms".into(), (stage.elapsed().as_millis() as u64).into());

    // Stage 7: original-goal resumption by the real worker binary (--no-llm).
    let stage = Instant::now();
    let resume_outcome = spawn_worker_once(db, sandbox_root, worker_id)?;
    if resume_outcome["goal_id"] != goal_id || resume_outcome["task_status"] != "completed" {
        return Err(anyhow!(
            "resumption failed: worker outcome was {resume_outcome}"
        ));
    }
    let artifact_id = resume_outcome["result_artifact_ref"]
        .as_str()
        .ok_or_else(|| anyhow!("resumed task produced no artifact ref"))?
        .to_string();
    let artifact_digest = resume_outcome["result_digest_sha256"]
        .as_str()
        .ok_or_else(|| anyhow!("resumed task produced no artifact digest"))?
        .to_string();
    if !artifact_id.starts_with("xlsx-task-") {
        return Err(anyhow!("resumed task artifact is not a workbook: {artifact_id}"));
    }
    stage_ms.insert("resumption_ms".into(), (stage.elapsed().as_millis() as u64).into());

    // Stage 8: download the actual artifact and verify it independently (Python
    // stdlib OOXML parse), cell by cell, against the normalized table.
    let stage = Instant::now();
    let downloaded = {
        let store = open_store(db)?;
        download_workbook_artifact(&store, &artifact_id, "notes.local", artifact_out)?
    };
    if downloaded["sha256"] != artifact_digest {
        return Err(anyhow!("downloaded workbook digest differs from the task receipt"));
    }
    let bytes = std::fs::read(artifact_out)?;
    if sha256_hex(&bytes) != artifact_digest {
        return Err(anyhow!("downloaded workbook bytes differ from the task receipt"));
    }
    if bytes.len() as u64 != downloaded["byte_len"].as_u64().unwrap_or(0) {
        return Err(anyhow!("downloaded workbook byte length differs from the receipt"));
    }
    let audit = verify_xlsx_independently_with_python(&bytes, &[])?;
    let provenance = format!(
        "task:{task_id}|input:{input_sha256}|program:{}",
        promotion.program_digest
    );
    let mut expected_cells: Vec<String> = vec![
        "Sheet: ExtractedTable".to_string(),
        format!("Provenance: {provenance}"),
    ];
    expected_cells.extend(
        spec.expected_normalized_table
            .iter()
            .flatten()
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty()),
    );
    if audit.sheet_count != 1 || audit.recovered_cells != expected_cells {
        return Err(anyhow!(
            "independent workbook verification failed: recovered cells differ from the normalized table (recovered={:?})",
            audit.recovered_cells
        ));
    }
    if expected_cells.iter().any(|c| c.starts_with('=')) {
        return Err(anyhow!("workbook contains a formula cell"));
    }
    if audit.recovered_cells.len() as u64 != downloaded["verified_cells"].as_u64().unwrap_or(0) {
        return Err(anyhow!("verified cell count differs between publication and download"));
    }
    let verified_cells = downloaded["verified_cells"].as_u64().unwrap_or(0);
    stage_ms.insert("artifact_ms".into(), (stage.elapsed().as_millis() as u64).into());

    // Stage 9: reuse of the promoted, persisted program on unseen inputs with
    // ALL LLM inference disabled (pure `apply_program`; no inference backend
    // exists in this path, and the worker ran with --no-llm throughout).
    let stage = Instant::now();
    let reuse = {
        let store = open_store(db)?;
        let registry = store.load_asda_registry()?;
        let active = registry
            .active_skill(SYNTH_TABLE_CAPABILITY)
            .ok_or_else(|| anyhow!("synthesized skill is not active at reuse time"))?;
        if active.artifact_digest_sha256 != promotion.program_digest {
            return Err(anyhow!("active skill digest changed before reuse"));
        }
        let content = active
            .artifact_content_json
            .clone()
            .ok_or_else(|| anyhow!("active skill carries no program content"))?;
        let program = program_from_digest_bound_json(&content, &promotion.program_digest)?;
        let mut passed = 0usize;
        let mut failed = 0usize;
        let mut abstained = 0usize;
        let mut latencies_us = Vec::new();
        let mut per_case = Vec::new();
        for case in &spec.reuse {
            let started = Instant::now();
            let outcome = apply_program(&program, &case.input);
            let latency_us = started.elapsed().as_micros() as u64;
            latencies_us.push(latency_us);
            match outcome {
                Ok(applied) if applied.table == case.expected && !case.expect_abstain => {
                    passed += 1;
                    per_case.push(serde_json::json!({"label": case.label, "result": "pass", "latency_us": latency_us}));
                }
                Ok(applied) => {
                    failed += 1;
                    let detail = if case.expect_abstain {
                        "expected abstention but produced output".to_string()
                    } else {
                        format!("output differed: got {:?}", applied.table)
                    };
                    per_case.push(serde_json::json!({"label": case.label, "result": "fail", "latency_us": latency_us, "detail": detail}));
                }
                Err(error) => {
                    if case.expect_abstain {
                        abstained += 1;
                        per_case.push(serde_json::json!({"label": case.label, "result": "abstain", "latency_us": latency_us, "detail": error.to_string()}));
                    } else {
                        failed += 1;
                        per_case.push(serde_json::json!({"label": case.label, "result": "fail", "latency_us": latency_us, "detail": format!("unexpected abstention: {error}")}));
                    }
                }
            }
        }
        if failed > 0 {
            return Err(anyhow!(
                "reuse failed on {failed} unseen input(s): {}",
                serde_json::to_string(&per_case)?
            ));
        }
        serde_json::json!({"total": spec.reuse.len(), "passed": passed, "failed": failed, "abstained": abstained, "latencies_us": latencies_us, "cases": per_case})
    };
    stage_ms.insert("reuse_ms".into(), (stage.elapsed().as_millis() as u64).into());

    let program: cognitive_cognition::bounded_synthesis::Program =
        serde_json::from_str(&promotion.program_json)?;
    let evidence = serde_json::json!({
        "run": "continuous-run",
        "run_label": spec.run_label,
        "spec_sha256": spec_sha256,
        "completed_end_to_end": true,
        "originating_goal_id": goal_id,
        "task_id": task_id,
        "gap_id": gap_id,
        "research_grant_digest": grant_digest,
        "research": {
            "url": research_evidence.url,
            "revision_sha256": research_evidence.revision_sha256,
            "byte_len": research_evidence.byte_len,
            "retrieved_at_ms": research_evidence.retrieved_at_ms,
            "supporting_passage": research_evidence.supporting_passage,
            "attempts": research.attempts,
        },
        "synthesis": {
            "kind": promotion.kind,
            "program_digest_sha256": promotion.program_digest,
            "program_ops": serde_json::to_value(&program.ops)?,
            "candidates_evaluated": promotion.candidates_evaluated,
            "expansions_attempted": promotion.expansions_attempted,
            "single_op_refutations": promotion.single_op_refutations,
            "composition_refutations": promotion.composition_refutations,
            "elapsed_ms": promotion.elapsed_ms,
            "train_examples": promotion.train_examples,
            "train_passed": promotion.train_passed,
            "peak_rss_kib_before": rss_before_synthesis,
            "peak_rss_kib_after": rss_after_synthesis,
            "registry_revision": promotion.registry_revision,
        },
        "holdout": {
            "total": promotion.holdout.total,
            "passed": promotion.holdout.passed,
            "failed": promotion.holdout.failed,
            "abstained": promotion.holdout.abstained,
            "program_digest": promotion.holdout.program_digest,
            "latencies_us": promotion.holdout.latencies_us,
            "failures": promotion.holdout.failures,
        },
        "candidate_id": promotion.candidate_id,
        "approval": {
            "digest": promotion.program_digest,
            "task_status_after_approve": "queued",
            "wrong_digest_denied": true,
            "wrong_activation_digest_denied": promotion.wrong_digest_activation_denied,
            "pause_activation_denied": promotion.pause_activation_denied,
        },
        "artifact": {
            "artifact_id": artifact_id,
            "sha256": artifact_digest,
            "byte_len": bytes.len(),
            "verified_cells": verified_cells,
            "path": artifact_out,
            "independent_python_verified": true,
            "recovered_cells": audit.recovered_cells.len(),
        },
        "reuse": reuse,
        "measurements": {
            "stage_ms": stage_ms,
            "total_ms": run_started.elapsed().as_millis() as u64,
            "peak_rss_kib_before": rss_before,
            "peak_rss_kib_after": peak_rss_kib(),
            "llm_calls": 0,
            "llm_tokens": 0,
        },
    });
    std::fs::write(evidence_out, serde_json::to_string_pretty(&evidence)?)?;
    Ok(evidence)
}
