//! Deterministic, network-free ATS fixture workflow.
use std::collections::{BTreeMap, BTreeSet};

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

use crate::{ApplicationSnapshot, CandidateProfile};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    NeedsAnswers,
    ReadyForApproval,
    Approved,
    UnknownOutcome,
    SubmittedConfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub name: String,
    pub values: BTreeMap<String, String>,
    pub issues: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub id: String,
    pub snapshot_id: String,
    pub platform: String,
    pub job_id: String,
    pub steps: Vec<Step>,
    pub state: State,
    pub preview_sha256: String,
    pub version: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub reference: String,
    pub application_id: String,
    pub preview_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MockApplication {
    pub draft: Draft,
    accepted_receipt: Option<Receipt>,
    approval_expires_at_ms: Option<i64>,
}

impl MockApplication {
    pub fn prepare(
        snapshot: &ApplicationSnapshot,
        profile: &CandidateProfile,
        answers: &BTreeMap<String, String>,
        now_ms: i64,
    ) -> Result<Self, ContractError> {
        let job = &snapshot.job;
        // Select fixtures by their exact content. URLs in these fixtures are display metadata.
        let fixture = match job.ats_platform.as_str() {
            "greenhouse" => include_str!("../../../fixtures/ats/greenhouse_systems_rust.json"),
            "lever" => include_str!("../../../fixtures/ats/lever_distributed_runtime.json"),
            "ashby" => include_str!("../../../fixtures/ats/ashby_security_sandbox.json"),
            _ => return Err(invalid("unsupported mock fixture")),
        };
        if *job != crate::JobPosting::parse_json(fixture)? {
            return Err(invalid("mock workflow requires an exact bundled synthetic job"));
        }

        let identity = serde_json::to_vec(&(&job.ats_platform, &job.ats_job_id))
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        let id = format!("mock-{}", sha256_hex(&identity));
        let mut plan = crate::plan_form_fill(job, profile, &snapshot.resume);
        let mut steps = ["Contact", "Résumé upload", "Questionnaire"]
            .map(|name| Step {
                name: name.into(),
                values: BTreeMap::new(),
                issues: BTreeMap::new(),
            });
        let mut allowed = BTreeSet::new();
        for field in &job.fields {
            let group = match field.semantic.as_str() {
                "resume_file" => 1,
                "full_name" | "first_name" | "last_name" | "email" | "location" => 0,
                _ => 2,
            };
            let step = &mut steps[group];
            let key = &field.field_id;
            if group != 1 {
                allowed.insert(key);
            }
            if answers.contains_key(key) && group == 1 {
                return Err(invalid("upload must use the frozen résumé"));
            }
            let proposed = plan.filled.iter().find(|fill| fill.field_id == *key);
            // A profile answer cannot stand in for consent to this specific form.
            let value = answers.get(key).or_else(|| {
                proposed.filter(|_| field.semantic != "privacy_consent").map(|fill| &fill.value)
            });
            let issue = match value.map(|s| s.trim()) {
                None | Some("") if field.required || answers.contains_key(key) => {
                    Some("Owner input required")
                }
                Some(v) if field.semantic == "email" && !valid_email(v) => {
                    Some("Enter a valid email address")
                }
                Some(v) if group == 1 && v != format!("resume_snapshot:{}", snapshot.resume.content_sha256) => {
                    Some("Résumé does not match the frozen upload")
                }
                Some(_) if group == 1 && snapshot.resume.lines.is_empty() => {
                    Some("Résumé upload is empty")
                }
                Some(v) if field.semantic == "privacy_consent" && v != "yes" => {
                    Some("This mock form requires explicit consent")
                }
                Some(v) if field.sensitive && field.required && !matches!(v, "yes" | "no") => {
                    Some("Enter yes or no for this fixture question")
                }
                _ => None,
            };
            if let Some(issue) = issue {
                step.issues.insert(key.clone(), format!("{} — {issue}", field.label));
            } else if let Some(value) = value {
                step.values.insert(key.clone(), value.clone());
            }
        }
        if answers.keys().any(|key| !allowed.contains(key)) {
            return Err(invalid("unknown mock field ID"));
        }
        for reason in plan.blocking_reasons.drain(..).filter(|reason| {
            reason.starts_with("captcha_") || reason.starts_with("mfa_")
        }) {
            steps[2].issues.insert(reason.clone(), reason);
        }
        let preview = serde_json::to_vec(&(&id, &snapshot.snapshot_id, &steps))
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        let state = if steps.iter().any(|s| !s.issues.is_empty()) {
            State::NeedsAnswers
        } else {
            State::ReadyForApproval
        };
        Ok(Self {
            draft: Draft {
                id,
                snapshot_id: snapshot.snapshot_id.clone(),
                platform: job.ats_platform.clone(),
                job_id: job.ats_job_id.clone(),
                steps: steps.into(),
                state,
                preview_sha256: sha256_hex(&preview),
                version: 1,
                updated_at_ms: now_ms,
            },
            accepted_receipt: None,
            approval_expires_at_ms: None,
        })
    }

    pub fn awaiting_approval(&self, now_ms: i64) -> bool {
        self.draft.state == State::ReadyForApproval
            || (self.draft.state == State::Approved && self.approval_expired(now_ms))
    }

    fn approval_expired(&self, now_ms: i64) -> bool {
        self.approval_expires_at_ms.is_none_or(|expires| now_ms >= expires)
    }

    pub fn approve(&mut self, digest: &str, now_ms: i64) -> Result<(), ContractError> {
        if !self.awaiting_approval(now_ms) || self.draft.preview_sha256 != digest {
            return Err(invalid("approval requires the exact ready preview"));
        }
        self.approval_expires_at_ms = Some(now_ms.saturating_add(15 * 60 * 1000));
        self.draft.state = State::Approved;
        Ok(())
    }

    pub fn submit(&mut self, lose_receipt: bool, now_ms: i64) -> Result<(), ContractError> {
        if self.draft.state != State::Approved || self.approval_expired(now_ms) {
            return Err(invalid("mock submission requires an unused approval"));
        }
        self.accepted_receipt = Some(Receipt {
            reference: format!("fixture-receipt-{}", self.draft.preview_sha256),
            application_id: self.draft.id.clone(),
            preview_sha256: self.draft.preview_sha256.clone(),
        });
        if lose_receipt {
            self.draft.state = State::UnknownOutcome;
        } else {
            self.draft.state = State::SubmittedConfirmed;
        }
        Ok(())
    }

    pub fn reconcile(&mut self) -> Result<(), ContractError> {
        if self.draft.state != State::UnknownOutcome {
            return Err(invalid("no uncertain mock submission to reconcile"));
        }
        if self.accepted_receipt.as_ref().is_some_and(|receipt| {
            receipt.application_id == self.draft.id
                && receipt.preview_sha256 == self.draft.preview_sha256
        }) {
            self.draft.state = State::SubmittedConfirmed;
        }
        Ok(())
    }

    pub fn receipt(&self) -> Option<&Receipt> {
        if self.draft.state == State::SubmittedConfirmed {
            self.accepted_receipt.as_ref()
        } else {
            None
        }
    }
}

fn valid_email(value: &str) -> bool {
    value.split_once('@').is_some_and(|(name, domain)| {
        !name.is_empty() && domain.contains('.') && !domain.contains('@')
            && !value.chars().any(char::is_whitespace)
    })
}

fn invalid(reason: &str) -> ContractError {
    ContractError::InvalidState(reason.into())
}
