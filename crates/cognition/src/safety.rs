//! Increment A P0 safety & scheduling primitives (§21.1 COG-14, §21.11 SEC-11 & SEC-12):
//! - Wall-clock health and backward drift detection (`SEC-11`)
//! - Resource pressure admission control prioritizing controller & interactive work (`SEC-12`)
//! - Explicit epistemic distinction (`Confirmed`, `Inferred`, `Unknown`) gating durable facts (`COG-14`)

use cognitive_contracts::ContractError;
use serde::{Deserialize, Serialize};

const MIN_HARD_DISK_FLOOR_BYTES: u64 = 64 * 1024 * 1024;
const SOFT_DISK_RESERVE_BYTES: u64 = 512 * 1024 * 1024;
const MIN_BACKGROUND_FREE_RAM_PCT: u8 = 15;
const INTERACTIVE_PRIORITY_THRESHOLD: i32 = 80;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockHealthStatus {
    pub healthy: bool,
    pub drift_ms: i64,
    pub reason: Option<String>,
}

/// Checks monotonic clock health (`SEC-11`), rejecting non-positive wall clocks and backward
/// jumps exceeding `max_backward_jump_ms` so standing schedules never duplicate across clock skew.
pub fn check_clock_health(
    last_observed_ms: Option<i64>,
    now_ms: i64,
    max_backward_jump_ms: i64,
) -> ClockHealthStatus {
    if now_ms <= 0 {
        return ClockHealthStatus {
            healthy: false,
            drift_ms: now_ms,
            reason: Some("non_positive_wall_clock".into()),
        };
    }
    if let Some(prev) = last_observed_ms {
        let delta = now_ms - prev;
        if prev - now_ms > max_backward_jump_ms {
            return ClockHealthStatus {
                healthy: false,
                drift_ms: delta,
                reason: Some("backward_clock_jump_exceeded".into()),
            };
        }
        return ClockHealthStatus {
            healthy: true,
            drift_ms: delta,
            reason: None,
        };
    }
    ClockHealthStatus {
        healthy: true,
        drift_ms: 0,
        reason: None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceSnapshot {
    pub free_ram_pct: u8,
    pub free_disk_bytes: u64,
    pub thermal_throttled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdmissionDecision {
    pub admitted: bool,
    pub deferred_reason: Option<String>,
}

/// Resource-pressure admission controller (`SEC-12`): keeps high-priority interactive work and
/// Pi reminders (`priority >= 80`) admitted down to the hard disk floor while deferring lower-priority
/// background jobs under RAM, disk reserve, or thermal throttling pressure.
pub fn evaluate_admission(snapshot: &ResourceSnapshot, priority: i32) -> AdmissionDecision {
    if snapshot.free_disk_bytes < MIN_HARD_DISK_FLOOR_BYTES {
        return AdmissionDecision {
            admitted: false,
            deferred_reason: Some("hard_disk_floor_breached".into()),
        };
    }
    if priority >= INTERACTIVE_PRIORITY_THRESHOLD {
        return AdmissionDecision {
            admitted: true,
            deferred_reason: None,
        };
    }
    if snapshot.thermal_throttled {
        return AdmissionDecision {
            admitted: false,
            deferred_reason: Some("thermal_throttling_active".into()),
        };
    }
    if snapshot.free_ram_pct < MIN_BACKGROUND_FREE_RAM_PCT {
        return AdmissionDecision {
            admitted: false,
            deferred_reason: Some("low_free_ram_pressure".into()),
        };
    }
    if snapshot.free_disk_bytes < SOFT_DISK_RESERVE_BYTES {
        return AdmissionDecision {
            admitted: false,
            deferred_reason: Some("soft_disk_reserve_pressure".into()),
        };
    }
    AdmissionDecision {
        admitted: true,
        deferred_reason: None,
    }
}

/// Epistemic classification (`COG-14`) distinguishing verified owner/source facts from
/// model inferences and unknowns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EpistemicStatus {
    Confirmed,
    Inferred,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimProposal {
    pub subject: String,
    pub relation: String,
    pub value: String,
    pub status: EpistemicStatus,
    pub evidence_refs: Vec<String>,
    pub confidence_bp: u16,
}

/// Fails closed unless a claim is explicitly `Confirmed`, carries at least one non-empty
/// evidence reference, and meets the minimum confidence threshold (`5000` bp = 50%).
pub fn gate_durable_fact_promotion(claim: &ClaimProposal) -> Result<(), ContractError> {
    if claim.subject.trim().is_empty()
        || claim.relation.trim().is_empty()
        || claim.value.trim().is_empty()
    {
        return Err(ContractError::InvalidState(
            "claim subject, relation, and value must be non-empty".into(),
        ));
    }
    match claim.status {
        EpistemicStatus::Confirmed => {
            let has_evidence = !claim.evidence_refs.is_empty()
                && claim.evidence_refs.iter().all(|r| !r.trim().is_empty());
            if !has_evidence {
                return Err(ContractError::PolicyDenied {
                    reason: "confirmed claim lacks supporting evidence_refs".into(),
                });
            }
            if claim.confidence_bp < 5_000 {
                return Err(ContractError::PolicyDenied {
                    reason: format!(
                        "confirmed claim confidence {} bp below minimum 5000 bp",
                        claim.confidence_bp
                    ),
                });
            }
            Ok(())
        }
        EpistemicStatus::Inferred => Err(ContractError::PolicyDenied {
            reason: "inferred claim cannot be promoted to durable fact without confirmation".into(),
        }),
        EpistemicStatus::Unknown => Err(ContractError::PolicyDenied {
            reason: "abstained unknown claim cannot become durable fact".into(),
        }),
    }
}
