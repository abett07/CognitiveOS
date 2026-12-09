//! Career automation extensions: Job Discovery (`JOB-01`) & Evidence-Linked Cover Letters (`JOB-02`).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{evaluate_fit, CandidateProfile, JobPosting};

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
