//! Career automation extensions: Job Discovery (`JOB-01`) & Evidence-Linked Cover Letters (`JOB-02`).

use std::collections::{BTreeMap, BTreeSet};

use cognitive_contracts::ContractError;
use serde::{Deserialize, Serialize};

use crate::{evaluate_fit, ApplicationSnapshotSummary, CandidateProfile, JobPosting};

/// Deduplicates and filters job listings by required keywords (`JOB-01`).
pub fn discover_and_filter_jobs(
    listings: &[JobPosting],
    required_keywords: &[&str],
    seen_keys: &mut BTreeSet<String>,
) -> Vec<JobPosting> {
    let mut kept = Vec::new();
    for job in listings {
        if !seen_keys.insert(job.normalized_key()) {
            continue;
        }
        if required_keywords.is_empty() {
            kept.push(job.clone());
            continue;
        }
        let haystack = format!(
            "{} {} {}",
            job.title.to_ascii_lowercase(),
            job.required_skills.join(" ").to_ascii_lowercase(),
            job.description.to_ascii_lowercase()
        );
        if required_keywords
            .iter()
            .any(|kw| haystack.contains(&kw.to_ascii_lowercase()))
        {
            kept.push(job.clone());
        }
    }
    kept
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverLetterDraft {
    pub company: String,
    pub role_title: String,
    pub status: String,
    pub body: String,
    pub evidence_refs: Vec<String>,
}

/// Generates an evidence-linked `draft` cover letter grounded strictly in `owner_confirmed`
/// `CandidateProfile` facts & experience (`JOB-02`). Never fabricates unverified skills.
pub fn draft_evidence_linked_cover_letter(
    job: &JobPosting,
    profile: &CandidateProfile,
) -> CoverLetterDraft {
    let fit = evaluate_fit(job, profile);
    let candidate_name = profile
        .confirmed_fact("full_name")
        .map(|f| f.value.as_str())
        .unwrap_or("Applicant");

    let mut evidence_refs = Vec::new();
    if let Some(f) = profile.confirmed_fact("full_name") {
        evidence_refs.push(f.source_ref.clone());
    }

    let mut experience_lines = Vec::new();
    for exp in profile.confirmed_experience() {
        let overlap: Vec<&String> = exp
            .skills
            .iter()
            .filter(|s| fit.matched_skills.iter().any(|m| m.eq_ignore_ascii_case(s)))
            .collect();
        if !overlap.is_empty() {
            evidence_refs.push(format!("experience:{}", exp.item_id));
            experience_lines.push(format!(
                "- {} at {} ({}–{}): {} [source: experience:{}]",
                exp.role, exp.organization, exp.start, exp.end, exp.summary, exp.item_id
            ));
        }
    }

    let matched_line = if fit.matched_skills.is_empty() {
        "Verified background aligned with core role foundations.".to_string()
    } else {
        format!("Verified matching skills: {}.", fit.matched_skills.join(", "))
    };
    let gaps_note = if fit.missing_skills.is_empty() {
        String::new()
    } else {
        format!(
            "\nNote for owner review (unverified/missing in profile): {}",
            fit.missing_skills.join(", ")
        )
    };

    let body = format!(
        "Dear {} Hiring Team,\n\n\
         I am applying for the {} position. {}\n\n\
         Relevant verified experience:\n{}{}\n\n\
         Sincerely,\n{}",
        job.company,
        job.title,
        matched_line,
        if experience_lines.is_empty() {
            "- (No matching owner-confirmed experience items matched filter)".to_string()
        } else {
            experience_lines.join("\n")
        },
        gaps_note,
        candidate_name
    );

    CoverLetterDraft {
        company: job.company.clone(),
        role_title: job.title.clone(),
        status: "draft".to_string(),
        body,
        evidence_refs,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorrespondenceMessage {
    pub message_id: String,
    pub from_domain: String,
    pub subject: String,
    pub body: String,
    pub received_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorrespondenceMatch {
    pub message_id: String,
    pub matched_snapshot_id: Option<String>,
    pub classification: String,
    pub ambiguous: bool,
    pub candidate_snapshot_ids: Vec<String>,
}

/// Matches application correspondence against saved `ApplicationSnapshotSummary` rows (`JOB-05`).
/// Marks `ambiguous = true` and omits `matched_snapshot_id` when multiple candidates match.
pub fn reconcile_application_correspondence(
    msg: &CorrespondenceMessage,
    snapshots: &[ApplicationSnapshotSummary],
) -> CorrespondenceMatch {
    let lower_text = format!(
        "{} {}",
        msg.subject.to_ascii_lowercase(),
        msg.body.to_ascii_lowercase()
    );
    let classification = if lower_text.contains("interview") || lower_text.contains("screen") {
        "interview"
    } else if lower_text.contains("unfortunately") || lower_text.contains("rejected") {
        "rejection"
    } else if lower_text.contains("received") || lower_text.contains("confirmation") {
        "confirmation"
    } else {
        "other"
    }
    .to_string();

    let candidates: Vec<String> = snapshots
        .iter()
        .filter(|s| lower_text.contains(&s.company.to_ascii_lowercase()))
        .map(|s| s.snapshot_id.clone())
        .collect();

    let ambiguous = candidates.len() > 1;
    let matched_snapshot_id = if candidates.len() == 1 {
        Some(candidates[0].clone())
    } else {
        None
    };

    CorrespondenceMatch {
        message_id: msg.message_id.clone(),
        matched_snapshot_id,
        classification,
        ambiguous,
        candidate_snapshot_ids: candidates,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowupDraft {
    pub snapshot_id: String,
    pub company: String,
    pub status: String,
    pub body: String,
}

/// Generates a `draft`-only polite follow-up (`JOB-06`), refusing too-early (`< 7 days`) or
/// excessive (`>= 2 prior follow-ups`) outreach.
pub fn draft_application_followup(
    snapshot: &ApplicationSnapshotSummary,
    days_since_update: u32,
    prior_followups: u32,
) -> Result<FollowupDraft, ContractError> {
    if days_since_update < 7 {
        return Err(ContractError::PolicyDenied {
            reason: format!(
                "follow-up deferred: only {days_since_update} day(s) since last update (minimum 7)"
            ),
        });
    }
    if prior_followups >= 2 {
        return Err(ContractError::PolicyDenied {
            reason: format!(
                "follow-up cap reached ({prior_followups}/2 prior follow-ups sent); avoiding unwanted contact"
            ),
        });
    }
    Ok(FollowupDraft {
        snapshot_id: snapshot.snapshot_id.clone(),
        company: snapshot.company.clone(),
        status: "draft".to_string(),
        body: format!(
            "Hello {} Recruiting Team,\n\nI am checking in regarding my {} application (ref: {}). \
             Please let me know if any additional materials would be helpful.\n\nBest regards",
            snapshot.company, snapshot.title, snapshot.snapshot_id
        ),
    })
}

/// Role-specific mock interview prompts grounded in saved application metadata (`JOB-07`).
pub fn generate_mock_interview_questions(snapshot: &ApplicationSnapshotSummary) -> Vec<String> {
    vec![
        format!(
            "Walk through the architecture choices behind your work relevant to {} at {} (snapshot {}).",
            snapshot.title, snapshot.company, snapshot.snapshot_id
        ),
        format!(
            "What trade-offs or failure modes would you highlight first for the {} team?",
            snapshot.company
        ),
        format!(
            "Verify consistency against pinned résumé SHA-256 {} before answering deep technical follow-ups.",
            &snapshot.resume_sha256[..snapshot.resume_sha256.len().min(12)]
        ),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CareerFunnelMetrics {
    pub total_applications: usize,
    pub by_state: BTreeMap<String, usize>,
    pub submitted_count: usize,
    pub response_count: usize,
    pub response_rate_bp: u32,
}

/// Aggregates funnel counts with exact denominators (`JOB-09`).
pub fn compute_career_funnel(snapshots: &[ApplicationSnapshotSummary]) -> CareerFunnelMetrics {
    let mut by_state: BTreeMap<String, usize> = BTreeMap::new();
    let mut submitted_count = 0usize;
    let mut response_count = 0usize;

    for snap in snapshots {
        *by_state.entry(snap.submission_state.clone()).or_insert(0) += 1;
        if matches!(
            snap.submission_state.as_str(),
            "submitted" | "interview" | "rejected" | "offer"
        ) {
            submitted_count += 1;
        }
        if matches!(snap.submission_state.as_str(), "interview" | "rejected" | "offer") {
            response_count += 1;
        }
    }

    let response_rate_bp = if submitted_count == 0 {
        0
    } else {
        ((response_count as u64 * 10_000) / submitted_count as u64) as u32
    };

    CareerFunnelMetrics {
        total_applications: snapshots.len(),
        by_state,
        submitted_count,
        response_count,
        response_rate_bp,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobOfferInput {
    pub offer_id: String,
    pub company: String,
    pub base_salary_usd: u64,
    pub equity_annual_usd: Option<u64>,
    pub remote_policy: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferComparisonRow {
    pub offer_id: String,
    pub company: String,
    pub known_annual_comp_usd: u64,
    pub missing_terms: Vec<String>,
}

/// Compares offers while explicitly reporting missing/unconfirmed terms (`JOB-10`).
pub fn compare_job_offers(offers: &[JobOfferInput]) -> Vec<OfferComparisonRow> {
    let mut rows: Vec<OfferComparisonRow> = offers
        .iter()
        .map(|o| {
            let mut missing_terms = Vec::new();
            if o.equity_annual_usd.is_none() {
                missing_terms.push("equity_annual_usd".to_string());
            }
            if o.remote_policy.is_none() {
                missing_terms.push("remote_policy".to_string());
            }
            OfferComparisonRow {
                offer_id: o.offer_id.clone(),
                company: o.company.clone(),
                known_annual_comp_usd: o.base_salary_usd.saturating_add(o.equity_annual_usd.unwrap_or(0)),
                missing_terms,
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        b.known_annual_comp_usd
            .cmp(&a.known_annual_comp_usd)
            .then_with(|| a.offer_id.cmp(&b.offer_id))
    });
    rows
}
