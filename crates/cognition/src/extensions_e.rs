//! Increment E Opt-In Connector Guards (`INT-07`, `INT-12`), External Client Contract
//! (`INT-13`), and Side-Effect-Free Shadow Evaluation (`LRN-03`).

use cognitive_contracts::ContractError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectorActionCheck {
    pub connector_kind: String,
    pub scope: String,
    pub write_requested: bool,
    pub safety_critical: bool,
    pub explicit_approval_ref: Option<String>,
}

/// Read-only default guard for optional Dev (`INT-07`) & Smart-Home (`INT-12`) connectors.
pub fn evaluate_opt_in_connector_action(
    req: &ConnectorActionCheck,
    granted_scopes: &[&str],
) -> Result<(), ContractError> {
    if !granted_scopes.contains(&req.scope.as_str()) {
        return Err(ContractError::PolicyDenied {
            reason: format!(
                "connector '{}' lacks granted scope '{}'",
                req.connector_kind, req.scope
            ),
        });
    }
    if req.write_requested || req.safety_critical {
        let has_approval = req
            .explicit_approval_ref
            .as_deref()
            .is_some_and(|r| !r.trim().is_empty());
        if !has_approval {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "connector '{}' write/safety-critical action requires explicit_approval_ref",
                    req.connector_kind
                ),
            });
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalClientContract {
    pub client_id: String,
    pub api_major: u32,
    pub requested_scopes: Vec<String>,
}

/// Validates versioned local external client SDK contracts (`INT-13`).
pub fn validate_external_client_contract(
    contract: &ExternalClientContract,
    supported_major: u32,
    granted_scopes: &[&str],
) -> Result<(), ContractError> {
    if contract.api_major != supported_major {
        return Err(ContractError::InvalidState(format!(
            "incompatible external client API major {} (expected {})",
            contract.api_major, supported_major
        )));
    }
    if contract.requested_scopes.is_empty() {
        return Err(ContractError::PolicyDenied {
            reason: "external client must request >= 1 authorized scope".into(),
        });
    }
    for scope in &contract.requested_scopes {
        if !granted_scopes.contains(&scope.as_str()) {
            return Err(ContractError::Unauthorized(format!(
                "client '{}' requested unauthorized scope '{}'",
                contract.client_id, scope
            )));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShadowEvalCase {
    pub case_id: String,
    pub expected: String,
    pub baseline_actual: String,
    pub candidate_actual: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShadowEvalReport {
    pub total: usize,
    pub baseline_passed: usize,
    pub candidate_passed: usize,
    pub regressions: Vec<String>,
    pub external_effects_executed: bool,
    pub recommend_promote: bool,
}

/// Side-effect-free shadow replay comparison (`LRN-03`), blocking promotion if any baseline
/// passing case regresses under the candidate skill/route.
pub fn evaluate_shadow_replay(cases: &[ShadowEvalCase]) -> ShadowEvalReport {
    let mut baseline_passed = 0usize;
    let mut candidate_passed = 0usize;
    let mut regressions = Vec::new();

    for c in cases {
        let base_ok = c.baseline_actual == c.expected;
        let cand_ok = c.candidate_actual == c.expected;
        if base_ok {
            baseline_passed += 1;
        }
        if cand_ok {
            candidate_passed += 1;
        }
        if base_ok && !cand_ok {
            regressions.push(c.case_id.clone());
        }
    }

    let recommend_promote = !cases.is_empty()
        && regressions.is_empty()
        && candidate_passed >= baseline_passed;

    ShadowEvalReport {
        total: cases.len(),
        baseline_passed,
        candidate_passed,
        regressions,
        external_effects_executed: false,
        recommend_promote,
    }
}
