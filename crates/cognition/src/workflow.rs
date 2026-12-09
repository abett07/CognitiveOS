//! Deterministic Versioned Trigger-Condition-Action Workflows (`AUT-01`, `AUT-02`, `AUT-05`, `AUT-06`).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use cognitive_contracts::ContractError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConditionRule {
    Equals { key: String, value: String },
    KeyPresent { key: String },
}

impl ConditionRule {
    pub fn evaluate(&self, ctx: &BTreeMap<String, String>) -> bool {
        match self {
            Self::Equals { key, value } => ctx.get(key).is_some_and(|v| v == value),
            Self::KeyPresent { key } => ctx.get(key).is_some_and(|v| !v.trim().is_empty()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowStep {
    pub step_id: String,
    pub action_kind: String,
    #[serde(default)]
    pub condition: Option<ConditionRule>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub irreversible_external: bool,
    #[serde(default)]
    pub compensating_action: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowDefinition {
    pub workflow_id: String,
    pub version: i64,
    pub schema_version: u32,
    pub trigger_event_kind: String,
    pub required_scopes: Vec<String>,
    pub max_loop_iterations: u32,
    pub steps: Vec<WorkflowStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowDryRunReport {
    pub workflow_id: String,
    pub version: i64,
    pub executed_steps: Vec<String>,
    pub skipped_steps: Vec<String>,
    pub simulated: bool,
    pub external_effects_executed: bool,
}

/// Validates schema version, bounded iteration cap (`1..=32`), step uniqueness, and acyclicity.
pub fn validate_workflow_definition(def: &WorkflowDefinition) -> Result<Vec<String>, ContractError> {
    if def.workflow_id.trim().is_empty() || def.version < 1 || def.schema_version == 0 {
        return Err(ContractError::InvalidState(
            "workflow_id, version >= 1, and schema_version >= 1 are required".into(),
        ));
    }
    if !(1..=32).contains(&def.max_loop_iterations) {
        return Err(ContractError::InvalidState(
            "workflow max_loop_iterations must be in 1..=32".into(),
        ));
    }
    if def.steps.is_empty() || def.steps.len() > 128 {
        return Err(ContractError::InvalidState(
            "workflow must contain 1..=128 steps".into(),
        ));
    }

    let mut ids = BTreeSet::new();
    for step in &def.steps {
        if step.step_id.trim().is_empty() || step.action_kind.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "workflow step_id and action_kind must be non-empty".into(),
            ));
        }
        if !ids.insert(step.step_id.as_str()) {
            return Err(ContractError::InvalidState(format!(
                "duplicate workflow step_id '{}'",
                step.step_id
            )));
        }
    }

    let mut in_degree: BTreeMap<&str, usize> =
        def.steps.iter().map(|s| (s.step_id.as_str(), 0)).collect();
    let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();

    for step in &def.steps {
        let mut seen_deps = BTreeSet::new();
        for dep in &step.depends_on {
            if dep == &step.step_id || !ids.contains(dep.as_str()) {
                return Err(ContractError::InvalidState(format!(
                    "invalid dependency '{dep}' on step '{}'",
                    step.step_id
                )));
            }
            if seen_deps.insert(dep.as_str()) {
                *in_degree.get_mut(step.step_id.as_str()).unwrap() += 1;
                children
                    .entry(dep.as_str())
                    .or_default()
                    .push(step.step_id.as_str());
            }
        }
    }

    let mut queue: VecDeque<&str> = in_degree
        .iter()
        .filter(|(_, &d)| d == 0)
        .map(|(&id, _)| id)
        .collect();
    let mut order = Vec::with_capacity(def.steps.len());

    while let Some(curr) = queue.pop_front() {
        order.push(curr.to_string());
        if let Some(next_list) = children.get(curr) {
            let mut unlocked = Vec::new();
            for &ch in next_list {
                let deg = in_degree.get_mut(ch).unwrap();
                *deg -= 1;
                if *deg == 0 {
                    unlocked.push(ch);
                }
            }
            unlocked.sort_unstable();
            queue.extend(unlocked);
        }
    }

    if order.len() != def.steps.len() {
        return Err(ContractError::InvalidState(
            "dependency cycle detected in workflow definition".into(),
        ));
    }

    Ok(order)
}

/// Deterministically evaluates workflow branches in topological order with zero external effects.
pub fn dry_run_workflow(
    def: &WorkflowDefinition,
    context: &BTreeMap<String, String>,
) -> Result<WorkflowDryRunReport, ContractError> {
    let order = validate_workflow_definition(def)?;
    let by_id: BTreeMap<&str, &WorkflowStep> =
        def.steps.iter().map(|s| (s.step_id.as_str(), s)).collect();

    let mut executed_steps = Vec::new();
    let mut skipped_steps = Vec::new();

    for sid in order {
        let step = by_id[sid.as_str()];
        let cond_ok = step
            .condition
            .as_ref()
            .is_none_or(|c| c.evaluate(context));
        if cond_ok {
            executed_steps.push(sid);
        } else {
            skipped_steps.push(sid);
        }
    }

    Ok(WorkflowDryRunReport {
        workflow_id: def.workflow_id.clone(),
        version: def.version,
        executed_steps,
        skipped_steps,
        simulated: true,
        external_effects_executed: false,
    })
}

pub fn export_workflow_template(def: &WorkflowDefinition) -> Result<String, ContractError> {
    validate_workflow_definition(def)?;
    serde_json::to_string_pretty(def).map_err(|e| ContractError::Serialization(e.to_string()))
}

pub fn import_workflow_template(raw: &str) -> Result<WorkflowDefinition, ContractError> {
    let def: WorkflowDefinition = serde_json::from_str(raw)
        .map_err(|e| ContractError::Serialization(format!("workflow template: {e}")))?;
    validate_workflow_definition(&def)?;
    Ok(def)
}
