//! Hierarchical Goal & Task Dependency Graph (DAG), Dry-Run Plan Preview,
//! and Dynamic Replanning contracts (§8, Addendum COG-01, COG-02, AGT-01, AGT-08).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use cognitive_contracts::ContractError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalNodeSpec {
    pub node_id: String,
    #[serde(default)]
    pub parent_node_id: Option<String>,
    pub title: String,
    pub action_kind: String,
    pub payload_json: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalPlanSpec {
    pub nodes: Vec<GoalNodeSpec>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalNodeStatus {
    Pending,
    Ready,
    Completed,
    Failed,
    Blocked,
    Cancelled,
}

impl GoalNodeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Ready => "ready",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Blocked => "blocked",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, ContractError> {
        match raw {
            "pending" => Ok(Self::Pending),
            "ready" => Ok(Self::Ready),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            "blocked" => Ok(Self::Blocked),
            "cancelled" => Ok(Self::Cancelled),
            other => Err(ContractError::InvalidState(format!(
                "unknown goal node status '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalNodeView {
    pub node_id: String,
    pub goal_id: String,
    pub parent_node_id: Option<String>,
    pub title: String,
    pub action_kind: String,
    pub payload_json: String,
    pub payload_sha256: String,
    pub approval_digest_sha256: Option<String>,
    pub status: GoalNodeStatus,
    pub output_json: Option<String>,
    pub status_reason: Option<String>,
    pub version: i64,
    pub depends_on: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalPlanView {
    pub goal_id: String,
    pub nodes: Vec<GoalNodeView>,
}

/// Pure dry-run preview (`AGT-08`): never writes to disk or mutates durable state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanPreview {
    pub simulated: bool,
    pub effects_executed: bool,
    pub topological_order: Vec<String>,
    pub estimated_steps: usize,
    pub target_actions: Vec<String>,
}

fn valid_node_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// Validates hierarchy, uniqueness, dependency references, and acyclicity (Kahn topological sort).
/// Returns node IDs in deterministic topological execution order.
pub fn validate_dag(spec: &GoalPlanSpec) -> Result<Vec<String>, ContractError> {
    if spec.nodes.is_empty() || spec.nodes.len() > 256 {
        return Err(ContractError::InvalidState(
            "goal plan must contain 1..=256 nodes".into(),
        ));
    }

    let mut by_id: BTreeMap<&str, &GoalNodeSpec> = BTreeMap::new();
    for node in &spec.nodes {
        if !valid_node_id(&node.node_id) {
            return Err(ContractError::InvalidState(format!(
                "invalid node_id '{}'",
                node.node_id
            )));
        }
        if node.title.trim().is_empty() || node.action_kind.trim().is_empty() {
            return Err(ContractError::InvalidState(format!(
                "node '{}' must have non-empty title and action_kind",
                node.node_id
            )));
        }
        if by_id.insert(node.node_id.as_str(), node).is_some() {
            return Err(ContractError::InvalidState(format!(
                "duplicate node_id '{}'",
                node.node_id
            )));
        }
    }

    let mut in_degree: BTreeMap<&str, usize> = BTreeMap::new();
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for node in &spec.nodes {
        in_degree.insert(node.node_id.as_str(), 0);
    }

    for node in &spec.nodes {
        if let Some(parent) = node.parent_node_id.as_deref() {
            if parent == node.node_id {
                return Err(ContractError::InvalidState(format!(
                    "node '{}' cannot be its own parent",
                    node.node_id
                )));
            }
            if !by_id.contains_key(parent) {
                return Err(ContractError::InvalidState(format!(
                    "node '{}' references unknown parent_node_id '{parent}'",
                    node.node_id
                )));
            }
        }

        let mut seen_deps = BTreeSet::new();
        for dep in &node.depends_on {
            if dep == &node.node_id {
                return Err(ContractError::InvalidState(format!(
                    "self-dependency cycle on node '{}'",
                    node.node_id
                )));
            }
            if !by_id.contains_key(dep.as_str()) {
                return Err(ContractError::InvalidState(format!(
                    "node '{}' depends on unknown node '{dep}'",
                    node.node_id
                )));
            }
            if seen_deps.insert(dep.as_str()) {
                *in_degree.get_mut(node.node_id.as_str()).expect("node exists") += 1;
                dependents
                    .entry(dep.as_str())
                    .or_default()
                    .push(node.node_id.as_str());
            }
        }
    }

    let mut queue: VecDeque<&str> = in_degree
        .iter()
        .filter(|(_, &deg)| deg == 0)
        .map(|(&id, _)| id)
        .collect();
    let mut order = Vec::with_capacity(spec.nodes.len());

    while let Some(curr) = queue.pop_front() {
        order.push(curr.to_string());
        if let Some(children) = dependents.get(curr) {
            let mut next_ready = Vec::new();
            for &child in children {
                let deg = in_degree.get_mut(child).expect("child exists");
                *deg -= 1;
                if *deg == 0 {
                    next_ready.push(child);
                }
            }
            next_ready.sort_unstable();
            queue.extend(next_ready);
        }
    }

    if order.len() != spec.nodes.len() {
        return Err(ContractError::InvalidState(
            "dependency cycle detected in goal plan".into(),
        ));
    }

    Ok(order)
}

/// Validates and produces a dry-run execution preview without committing or executing any effects.
pub fn preview_plan(spec: &GoalPlanSpec) -> Result<PlanPreview, ContractError> {
    let order = validate_dag(spec)?;
    let by_id: BTreeMap<&str, &GoalNodeSpec> =
        spec.nodes.iter().map(|n| (n.node_id.as_str(), n)).collect();
    let target_actions = order
        .iter()
        .map(|id| format!("{}:{}", id, by_id[id.as_str()].action_kind))
        .collect();
    Ok(PlanPreview {
        simulated: true,
        effects_executed: false,
        estimated_steps: order.len(),
        topological_order: order,
        target_actions,
    })
}
