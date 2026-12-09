//! §12 career pipeline (deterministic, offline-capable) and §16.4 interview briefs.
//!
//! Invariants:
//! - Only `owner_confirmed` profile facts may enter a résumé, form answer or brief.
//! - Sensitive, legal, work-authorization and demographic fields are NEVER inferred; they pause
//!   for owner review unless an owner-confirmed answer exists for that exact semantic key.
//! - Optional demographic answers are excluded from interview briefs.
//! - CAPTCHA/MFA pages pause; there is no bypass path.
//! - Application snapshots are immutable and content-addressed (SHA-256).

pub mod chromium_cdp;
pub mod extensions;
pub mod html_ats;
pub mod mock_ats;
pub use extensions::{
    compare_job_offers, compute_career_funnel, discover_and_filter_jobs,
    draft_application_followup, draft_evidence_linked_cover_letter,
    generate_mock_interview_questions, reconcile_application_correspondence, CareerFunnelMetrics,
    CorrespondenceMatch, CorrespondenceMessage, CoverLetterDraft, FollowupDraft, JobOfferInput,
    OfferComparisonRow,
};

use std::collections::{BTreeMap, BTreeSet};

use cognitive_contracts::ops::CommitmentRecord;
use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateProfileSummary {
    pub profile_id: String,
    pub full_name: Option<String>,
    pub experience_count: usize,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationSnapshotSummary {
    pub snapshot_id: String,
    pub ats_platform: String,
    pub ats_job_id: String,
    pub company: String,
    pub title: String,
    pub resume_sha256: String,
    pub submission_state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MockApplicationView {
    pub draft: mock_ats::Draft,
    pub receipt: Option<mock_ats::Receipt>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MockDecisionWire {
    Revise { answers: BTreeMap<String, String> },
    Approve { preview_sha256: String },
    Submit { lose_receipt: bool },
    Reconcile,
}

/// Authenticated controller career operations shared across local CLI and remote HTTP RPC (§12, §16.4).
/// Note: `save_candidate_profile` and `delete_memory_cascade` stay strictly on the local owner CLI.
pub trait CareerHost: Send + 'static {
    fn list_candidate_profiles(&self) -> Result<Vec<CandidateProfileSummary>, ContractError>;

    fn list_application_snapshots(&self) -> Result<Vec<ApplicationSnapshotSummary>, ContractError>;

    fn list_mock_applications(&self) -> Result<Vec<MockApplicationView>, ContractError>;

    fn prepare_career_application(
        &mut self,
        profile_id: &str,
        job: &JobPosting,
        now_ms: i64,
    ) -> Result<PreparedApplication, ContractError>;

    fn start_mock_application(
        &mut self,
        profile_id: &str,
        snapshot_id: &str,
        now_ms: i64,
    ) -> Result<mock_ats::Draft, ContractError>;

    fn inspect_mock_application(&self, id: &str) -> Result<MockApplicationView, ContractError>;

    fn decide_mock_application(
        &mut self,
        id: &str,
        expected_version: i64,
        decision: MockDecisionWire,
        now_ms: i64,
    ) -> Result<MockApplicationView, ContractError>;

    fn prepare_interview_brief(
        &mut self,
        snapshot_id: &str,
        now_ms: i64,
    ) -> Result<InterviewBrief, ContractError>;

    fn record_interview_followup(
        &mut self,
        snapshot_id: &str,
        title: Option<&str>,
        due_local_date: &str,
        timezone: &str,
        now_ms: i64,
    ) -> Result<CommitmentRecord, ContractError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedApplication {
    pub snapshot: ApplicationSnapshot,
    pub fit: FitAssessment,
    pub form_plan: FormFillPlan,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AtsField {
    pub field_id: String,
    pub label: String,
    pub semantic: String,
    pub required: bool,
    pub sensitive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobPosting {
    pub ats_platform: String,
    pub ats_job_id: String,
    pub company: String,
    pub title: String,
    pub source_url: String,
    pub location: String,
    pub required_skills: Vec<String>,
    pub description: String,
    pub captcha_present: bool,
    pub mfa_required: bool,
    pub fields: Vec<AtsField>,
}

impl JobPosting {
    pub fn parse_json(raw: &str) -> Result<Self, ContractError> {
        serde_json::from_str(raw).map_err(|e| ContractError::Serialization(format!("job: {e}")))
    }

    /// Duplicate-detection key from ATS identity plus normalized employer/role (§12 step 1).
    pub fn normalized_key(&self) -> String {
        let norm = |s: &str| {
            s.to_ascii_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect::<String>()
                .split('-')
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join("-")
        };
        format!(
            "{}:{}:{}:{}",
            self.ats_platform,
            self.ats_job_id,
            norm(&self.company),
            norm(&self.title)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileFact {
    pub key: String,
    pub value: String,
    /// Must be `owner_confirmed` to be usable.
    pub source_kind: String,
    pub source_ref: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExperienceItem {
    pub item_id: String,
    pub role: String,
    pub organization: String,
    pub start: String,
    pub end: String,
    pub skills: Vec<String>,
    pub summary: String,
    pub source_kind: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CandidateProfile {
    pub facts: Vec<ProfileFact>,
    pub experience: Vec<ExperienceItem>,
    /// Owner-confirmed answers to sensitive semantic keys (e.g. `work_authorization_us`).
    pub confirmed_sensitive_answers: BTreeMap<String, String>,
}

impl CandidateProfile {
    fn confirmed_fact(&self, key: &str) -> Option<&ProfileFact> {
        self.facts
            .iter()
            .find(|f| f.key == key && f.source_kind == "owner_confirmed")
    }

    fn confirmed_experience(&self) -> impl Iterator<Item = &ExperienceItem> {
        self.experience
            .iter()
            .filter(|e| e.source_kind == "owner_confirmed")
    }
}

fn skill_matches(a: &str, b: &str) -> bool {
    let a = a.to_ascii_lowercase();
    let b = b.to_ascii_lowercase();
    !a.trim().is_empty() && a.trim() == b.trim()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FitAssessment {
    pub matched_skills: Vec<String>,
    pub missing_skills: Vec<String>,
    pub mismatches: Vec<String>,
    pub score_bp: u32,
}

/// Deterministic fit explanation against verified facts and preferences (§12 step 2).
pub fn evaluate_fit(job: &JobPosting, profile: &CandidateProfile) -> FitAssessment {
    let owned: BTreeSet<String> = profile
        .confirmed_experience()
        .flat_map(|e| e.skills.iter().cloned())
        .collect();

    let mut matched = Vec::new();
    let mut missing = Vec::new();
    for req in &job.required_skills {
        if owned.iter().any(|s| skill_matches(s, req)) {
            matched.push(req.clone());
        } else {
            missing.push(req.clone());
        }
    }

    let mut mismatches = Vec::new();
    if let Some(pref) = profile.confirmed_fact("work_arrangement_preference") {
        let wants_remote = pref.value.to_ascii_lowercase().contains("remote");
        let job_onsite_only = job.location.to_ascii_lowercase().contains("on-site")
            && !job.location.to_ascii_lowercase().contains("remote");
        if wants_remote && job_onsite_only {
            mismatches.push(format!(
                "location '{}' conflicts with confirmed preference '{}'",
                job.location, pref.value
            ));
        }
    }

    let total = job.required_skills.len().max(1) as u32;
    FitAssessment {
        score_bp: (matched.len() as u32 * 10_000) / total,
        matched_skills: matched,
        missing_skills: missing,
        mismatches,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TailoredResume {
    pub job_key: String,
    pub lines: Vec<String>,
    /// Every line maps to an owner-confirmed experience item or fact.
    pub line_sources: Vec<String>,
    pub excluded_unverified_items: Vec<String>,
    pub diff_vs_base: Vec<String>,
    pub content_sha256: String,
}

/// Builds a targeted résumé strictly from owner-confirmed facts. Reorders by relevance;
/// never invents experience, credentials, dates or qualifications (§12 step 3).
pub fn build_tailored_resume(job: &JobPosting, profile: &CandidateProfile) -> TailoredResume {
    let mut scored: Vec<(&ExperienceItem, usize)> = profile
        .confirmed_experience()
        .map(|e| {
            let score = job
                .required_skills
                .iter()
                .filter(|r| e.skills.iter().any(|s| skill_matches(s, r)))
                .count();
            (e, score)
        })
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.item_id.cmp(&b.0.item_id)));

    let base_order: Vec<String> = profile
        .confirmed_experience()
        .map(|e| e.item_id.clone())
        .collect();

    let mut lines = Vec::new();
    let mut sources = Vec::new();
    if let Some(name) = profile.confirmed_fact("full_name") {
        lines.push(name.value.clone());
        sources.push(format!("fact:{}", name.source_ref));
    }
    for (e, _) in &scored {
        lines.push(format!(
            "{} — {} ({}–{}): {}",
            e.role, e.organization, e.start, e.end, e.summary
        ));
        sources.push(format!("experience:{}", e.item_id));
    }

    let tailored_order: Vec<String> = scored.iter().map(|(e, _)| e.item_id.clone()).collect();
    let diff_vs_base = if tailored_order == base_order {
        vec!["no_reordering".to_string()]
    } else {
        vec![format!(
            "reordered_by_relevance: {} -> {}",
            base_order.join(","),
            tailored_order.join(",")
        )]
    };

    let excluded = profile
        .experience
        .iter()
        .filter(|e| e.source_kind != "owner_confirmed")
        .map(|e| e.item_id.clone())
        .collect();

    let content_sha256 = sha256_hex(lines.join("\n").as_bytes());
    TailoredResume {
        job_key: job.normalized_key(),
        lines,
        line_sources: sources,
        excluded_unverified_items: excluded,
        diff_vs_base,
        content_sha256,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldFill {
    pub field_id: String,
    pub value: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PausedField {
    pub field_id: String,
    pub label: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormFillPlan {
    pub job_key: String,
    pub filled: Vec<FieldFill>,
    pub paused_for_owner: Vec<PausedField>,
    pub skipped_optional: Vec<String>,
    /// Non-empty means the workflow must stop and surface in Needs Review.
    pub blocking_reasons: Vec<String>,
    pub ready_for_preview: bool,
}

fn is_demographic(semantic: &str) -> bool {
    semantic.starts_with("demographic_")
}

/// Deterministic semantic field mapping (§12 steps 4–5). Sensitive answers come only from
/// owner-confirmed entries; optional demographic questions are skipped unless the owner
/// explicitly confirmed an answer; CAPTCHA/MFA always block.
pub fn plan_form_fill(
    job: &JobPosting,
    profile: &CandidateProfile,
    resume: &TailoredResume,
) -> FormFillPlan {
    let mut filled = Vec::new();
    let mut paused = Vec::new();
    let mut skipped = Vec::new();
    let mut blocking = Vec::new();

    if job.captcha_present {
        blocking.push("captcha_present_owner_must_complete_manually".to_string());
    }
    if job.mfa_required {
        blocking.push("mfa_required_owner_must_complete_manually".to_string());
    }

    for field in &job.fields {
        if field.sensitive || is_demographic(&field.semantic) || !matches!(field.semantic.as_str(),
            "full_name" | "first_name" | "last_name" | "email" | "location" | "github_url" | "resume_file") {
            if let Some(ans) = profile.confirmed_sensitive_answers.get(&field.semantic) {
                filled.push(FieldFill {
                    field_id: field.field_id.clone(),
                    value: ans.clone(),
                    source: format!("owner_confirmed_sensitive:{}", field.semantic),
                });
            } else if is_demographic(&field.semantic) && !field.required {
                skipped.push(field.field_id.clone());
            } else {
                paused.push(PausedField {
                    field_id: field.field_id.clone(),
                    label: field.label.clone(),
                    reason: "sensitive_or_legal_answer_requires_owner".to_string(),
                });
            }
            continue;
        }

        if field.semantic == "resume_file" {
            filled.push(FieldFill {
                field_id: field.field_id.clone(),
                value: format!("resume_snapshot:{}", resume.content_sha256),
                source: "tailored_resume".to_string(),
            });
            continue;
        }

        let derived = match field.semantic.as_str() {
            "full_name" => profile.confirmed_fact("full_name").cloned(),
            "first_name" => profile.confirmed_fact("first_name").cloned(),
            "last_name" => profile.confirmed_fact("last_name").cloned(),
            "email" => profile.confirmed_fact("email").cloned(),
            "location" => profile.confirmed_fact("location").cloned(),
            "github_url" => profile.confirmed_fact("github_url").cloned(),
            _ => None,
        };

        match derived {
            Some(f) => filled.push(FieldFill {
                field_id: field.field_id.clone(),
                value: f.value,
                source: format!("owner_confirmed:{}", f.source_ref),
            }),
            None if field.required => paused.push(PausedField {
                field_id: field.field_id.clone(),
                label: field.label.clone(),
                reason: "unknown_required_value_not_in_verified_profile".to_string(),
            }),
            None => skipped.push(field.field_id.clone()),
        }
    }

    if !paused.is_empty() {
        blocking.push(format!("{} field(s) await owner answers", paused.len()));
    }

    FormFillPlan {
        job_key: job.normalized_key(),
        ready_for_preview: blocking.is_empty(),
        filled,
        paused_for_owner: paused,
        skipped_optional: skipped,
        blocking_reasons: blocking,
    }
}

/// Immutable application snapshot (§12 step 3, §16.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationSnapshot {
    pub snapshot_id: String,
    pub job: JobPosting,
    pub resume: TailoredResume,
    pub confirmed_facts_used: Vec<ProfileFact>,
    pub experience_used: Vec<ExperienceItem>,
    pub submission_state: String,
}

impl ApplicationSnapshot {
    pub fn freeze(job: &JobPosting, profile: &CandidateProfile, resume: &TailoredResume) -> Result<Self, ContractError> {
        if *resume != build_tailored_resume(job, profile) {
            return Err(ContractError::InvalidState("resume does not match verified source profile".into()));
        }
        let confirmed_facts_used: Vec<ProfileFact> = profile
            .facts
            .iter()
            .filter(|f| f.source_kind == "owner_confirmed" && f.key == "full_name")
            .cloned()
            .collect();
        let experience_used: Vec<ExperienceItem> =
            profile.confirmed_experience().cloned().collect();
        let canonical = serde_json::json!({
            "job": job,
            "resume": resume,
            "facts": confirmed_facts_used,
            "experience": experience_used,
        })
        .to_string();
        Ok(Self {
            snapshot_id: format!("snap-{}", &sha256_hex(canonical.as_bytes())[..20]),
            job: job.clone(),
            resume: resume.clone(),
            confirmed_facts_used,
            experience_used,
            submission_state: "prepared_not_submitted".to_string(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BriefExample {
    pub requirement: String,
    pub experience_item_id: String,
    pub evidence: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterviewBrief {
    pub brief_id: String,
    pub snapshot_id: String,
    pub resume_sha256: String,
    pub role_title: String,
    pub company: String,
    pub role_requirements: Vec<String>,
    pub linked_examples: Vec<BriefExample>,
    pub preparation_questions: Vec<String>,
    pub questions_to_ask: Vec<String>,
    pub rendering_mode: String,
    pub editable_markdown: String,
}

/// §16.4: Builds a brief strictly from the frozen snapshot (not the live profile).
/// Works with inference unavailable (`template` mode). Demographic answers are excluded.
pub fn prepare_interview_brief(snapshot: &ApplicationSnapshot) -> InterviewBrief {
    let mut examples = Vec::new();
    let mut prep_questions = Vec::new();

    for req in &snapshot.job.required_skills {
        let hit = snapshot
            .experience_used
            .iter()
            .find(|e| e.skills.iter().any(|s| skill_matches(s, req)));
        match hit {
            Some(e) => examples.push(BriefExample {
                requirement: req.clone(),
                experience_item_id: e.item_id.clone(),
                evidence: format!("{} at {}: {}", e.role, e.organization, e.summary),
            }),
            None => prep_questions.push(format!(
                "No verified experience for '{req}': how will you address this requirement?"
            )),
        }
    }

    let questions_to_ask = vec![
        format!(
            "How does the {} team measure success in the first 90 days?",
            snapshot.job.title
        ),
        "What are the main reliability or operational constraints in this role?".to_string(),
    ];

    let mut md = format!(
        "# Interview Brief — {} at {}\n\nSnapshot: `{}`  \nRésumé SHA-256: `{}`\n\n## Role requirements\n",
        snapshot.job.title, snapshot.job.company, snapshot.snapshot_id, snapshot.resume.content_sha256
    );
    md.push_str(&format!("\n## Saved job description\n{}\n\n## Exact prepared résumé\n{}\n\n## Requirements\n", snapshot.job.description, snapshot.resume.lines.join("\n")));
    for r in &snapshot.job.required_skills {
        md.push_str(&format!("- {r}\n"));
    }
    md.push_str("\n## Linked examples\n");
    for ex in &examples {
        md.push_str(&format!(
            "- **{}** ← `{}`: {}\n",
            ex.requirement, ex.experience_item_id, ex.evidence
        ));
    }
    md.push_str("\n## Preparation questions (missing evidence)\n");
    for q in &prep_questions {
        md.push_str(&format!("- {q}\n"));
    }
    md.push_str("\n## Questions to ask\n");
    for q in &questions_to_ask {
        md.push_str(&format!("- {q}\n"));
    }

    InterviewBrief {
        brief_id: format!("brief-{}", &sha256_hex(md.as_bytes())[..16]),
        snapshot_id: snapshot.snapshot_id.clone(),
        resume_sha256: snapshot.resume.content_sha256.clone(),
        role_title: snapshot.job.title.clone(),
        company: snapshot.job.company.clone(),
        role_requirements: snapshot.job.required_skills.clone(),
        linked_examples: examples,
        preparation_questions: prep_questions,
        questions_to_ask,
        rendering_mode: "template_inference_unavailable".to_string(),
        editable_markdown: md,
    }
}
