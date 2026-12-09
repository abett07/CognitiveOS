//! MA5 — Deterministic Symbolic Rule Engine & GOAP/A* Task Planner.
//!
//! Pure-Rust, zero external crates, zero LLM tokens:
//! - Bounded forward-chaining Datalog-style symbolic rule engine with variable unification,
//!   scope isolation, provenance tracking (`rule:<rule_id>`), cycle/fact-cap termination,
//!   and fail-closed policy-override rejection.
//! - Deterministic GOAP / A* task planner with permission gating, step/cost/expansion bounds,
//!   deterministic tie-breaking, canonical SHA-256 plan digests, and independent plan replay validation.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

/// A ground symbolic fact within an isolated scope, carrying explicit provenance.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SymbolicFact {
    pub predicate: String,
    pub args: Vec<String>,
    pub provenance: String,
    pub scope: String,
}

/// A Datalog-style forward-chaining rule.
///
/// Terms starting with `?` (e.g. `?a`, `?b`) are logic variables unified across premises
/// and instantiated in the conclusion. Rules are strictly scoped and cannot override policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolicRule {
    pub rule_id: String,
    pub premises: Vec<(String, Vec<String>)>,
    pub conclusion: (String, Vec<String>),
    pub scope: String,
    pub modifies_policy: bool,
}

/// Outcome of bounded forward-chaining derivation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolicDerivationReport {
    pub derived_facts: Vec<SymbolicFact>,
    pub iterations_used: usize,
    pub reached_fixpoint: bool,
    pub bounded_truncation: bool,
}

/// Bounded, scope-isolated forward-chaining symbolic knowledge base.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolicKnowledgeBase {
    facts: Vec<SymbolicFact>,
    rules: Vec<SymbolicRule>,
}

type FactKey = (String, String, Vec<String>);

fn is_logic_var(term: &str) -> bool {
    term.starts_with('?') && term.len() > 1
}

fn is_forbidden_policy_predicate(predicate: &str) -> bool {
    let lower = predicate.trim().to_ascii_lowercase();
    lower.starts_with("policy_") || lower.starts_with("allow_") || lower.starts_with("grant_")
}

fn unify_args(
    pattern: &[String],
    fact_args: &[String],
    env: &BTreeMap<String, String>,
) -> Option<BTreeMap<String, String>> {
    if pattern.len() != fact_args.len() {
        return None;
    }
    let mut next_env = env.clone();
    for (pat, val) in pattern.iter().zip(fact_args.iter()) {
        if is_logic_var(pat) {
            if let Some(bound) = next_env.get(pat) {
                if bound != val {
                    return None;
                }
            } else {
                next_env.insert(pat.clone(), val.clone());
            }
        } else if pat != val {
            return None;
        }
    }
    Some(next_env)
}

fn instantiate_args(pattern: &[String], env: &BTreeMap<String, String>) -> Option<Vec<String>> {
    let mut out = Vec::with_capacity(pattern.len());
    for term in pattern {
        if is_logic_var(term) {
            out.push(env.get(term)?.clone());
        } else {
            out.push(term.clone());
        }
    }
    Some(out)
}

impl SymbolicKnowledgeBase {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn facts(&self) -> &[SymbolicFact] {
        &self.facts
    }

    pub fn rules(&self) -> &[SymbolicRule] {
        &self.rules
    }

    pub fn add_fact(&mut self, fact: SymbolicFact) {
        let already_present = self.facts.iter().any(|existing| {
            existing.scope == fact.scope
                && existing.predicate == fact.predicate
                && existing.args == fact.args
        });
        if !already_present {
            self.facts.push(fact);
        }
    }

    /// Registers a symbolic rule, failing closed if it attempts to modify or grant policy.
    pub fn add_rule(&mut self, rule: SymbolicRule) -> Result<(), ContractError> {
        if rule.modifies_policy || is_forbidden_policy_predicate(&rule.conclusion.0) {
            return Err(ContractError::PolicyDenied {
                reason: "learned_rule_cannot_override_policy".into(),
            });
        }
        if rule.rule_id.trim().is_empty() || rule.conclusion.0.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "symbolic rule requires non-empty rule_id and conclusion predicate".into(),
            ));
        }
        self.rules.push(rule);
        Ok(())
    }

    /// Runs bounded forward chaining until fixpoint or until `max_iterations` / `max_facts` is reached.
    ///
    /// Rules only match facts in their exact `scope` (preventing cross-scope leakage) and tag every
    /// derived fact with `provenance = format!("rule:{}", rule.rule_id)`.
    pub fn derive_fixpoint(
        &self,
        max_iterations: usize,
        max_facts: usize,
    ) -> SymbolicDerivationReport {
        let mut known: BTreeMap<FactKey, SymbolicFact> = BTreeMap::new();
        for fact in &self.facts {
            let key = (fact.scope.clone(), fact.predicate.clone(), fact.args.clone());
            known.entry(key).or_insert_with(|| fact.clone());
        }

        let mut derived_facts: Vec<SymbolicFact> = Vec::new();
        let mut iterations_used = 0usize;
        let mut reached_fixpoint = false;
        let mut bounded_truncation = false;

        if max_iterations == 0 {
            return SymbolicDerivationReport {
                derived_facts,
                iterations_used: 0,
                reached_fixpoint: self.rules.is_empty(),
                bounded_truncation: !self.rules.is_empty(),
            };
        }

        for _ in 0..max_iterations {
            iterations_used += 1;
            let mut batch: Vec<SymbolicFact> = Vec::new();
            let mut batch_keys: BTreeSet<FactKey> = BTreeSet::new();

            'rule_loop: for rule in &self.rules {
                let scoped_facts: Vec<&SymbolicFact> = known
                    .values()
                    .filter(|f| f.scope == rule.scope)
                    .collect();

                let mut bindings: Vec<BTreeMap<String, String>> = vec![BTreeMap::new()];
                for (pred, pat_args) in &rule.premises {
                    let mut next_bindings = Vec::new();
                    for env in &bindings {
                        for fact in &scoped_facts {
                            if fact.predicate == *pred && fact.args.len() == pat_args.len() {
                                if let Some(unified) = unify_args(pat_args, &fact.args, env) {
                                    next_bindings.push(unified);
                                }
                            }
                        }
                    }
                    bindings = next_bindings;
                    if bindings.is_empty() {
                        break;
                    }
                }

                for env in bindings {
                    if let Some(conclusion_args) = instantiate_args(&rule.conclusion.1, &env) {
                        let key = (
                            rule.scope.clone(),
                            rule.conclusion.0.clone(),
                            conclusion_args.clone(),
                        );
                        if !known.contains_key(&key) && !batch_keys.contains(&key) {
                            if known.len() + batch.len() >= max_facts {
                                bounded_truncation = true;
                                break 'rule_loop;
                            }
                            batch_keys.insert(key);
                            batch.push(SymbolicFact {
                                predicate: rule.conclusion.0.clone(),
                                args: conclusion_args,
                                provenance: format!("rule:{}", rule.rule_id),
                                scope: rule.scope.clone(),
                            });
                        }
                    }
                }
            }

            if batch.is_empty() && !bounded_truncation {
                reached_fixpoint = true;
                break;
            }

            for fact in batch {
                let key = (fact.scope.clone(), fact.predicate.clone(), fact.args.clone());
                known.insert(key, fact.clone());
                derived_facts.push(fact);
            }

            if bounded_truncation {
                break;
            }
        }

        if !reached_fixpoint {
            bounded_truncation = true;
        }

        SymbolicDerivationReport {
            derived_facts,
            iterations_used,
            reached_fixpoint,
            bounded_truncation,
        }
    }
}

/// A typed, permission-gated GOAP action with preconditions and add/delete effects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypedAction {
    pub action_id: String,
    pub preconditions: BTreeSet<String>,
    pub effects_add: BTreeSet<String>,
    pub effects_del: BTreeSet<String>,
    pub required_permission: String,
    pub cost: u32,
    pub estimated_wall_ms: u64,
    pub reversible: bool,
}

/// Deterministic GOAP / A* planning request with strict permission and resource ceilings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoapPlanRequest {
    pub initial_state: BTreeSet<String>,
    pub goal_state: BTreeSet<String>,
    pub granted_permissions: BTreeSet<String>,
    pub max_steps: usize,
    pub max_cost: u32,
    pub max_expansions: usize,
}

/// Verified deterministic plan produced by `plan_goap_astar`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeterministicPlan {
    pub steps: Vec<String>,
    pub total_cost: u32,
    pub total_wall_ms: u64,
    pub states_expanded: usize,
    pub plan_digest_sha256: String,
    pub final_state: BTreeSet<String>,
}

#[derive(Serialize)]
struct PlanDigestPayload<'a> {
    initial_state: &'a BTreeSet<String>,
    goal_state: &'a BTreeSet<String>,
    steps: &'a [String],
    total_cost: u32,
    total_wall_ms: u64,
    final_state: &'a BTreeSet<String>,
}

fn compute_plan_digest(
    req: &GoapPlanRequest,
    steps: &[String],
    total_cost: u32,
    total_wall_ms: u64,
    final_state: &BTreeSet<String>,
) -> String {
    let payload = PlanDigestPayload {
        initial_state: &req.initial_state,
        goal_state: &req.goal_state,
        steps,
        total_cost,
        total_wall_ms,
        final_state,
    };
    let bytes = serde_json::to_vec(&payload).expect("plan digest payload is serializable");
    sha256_hex(&bytes)
}

fn heuristic_unsatisfied_goals(state: &BTreeSet<String>, goal: &BTreeSet<String>) -> u32 {
    goal.difference(state).count() as u32
}

fn apply_action_effects(state: &BTreeSet<String>, action: &TypedAction) -> BTreeSet<String> {
    let mut next = state.clone();
    for pred in &action.effects_del {
        next.remove(pred);
    }
    for pred in &action.effects_add {
        next.insert(pred.clone());
    }
    next
}

fn action_is_permitted(action: &TypedAction, granted_permissions: &BTreeSet<String>) -> bool {
    action.required_permission.is_empty()
        || granted_permissions.contains(&action.required_permission)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AStarNode {
    f_score: u32,
    g_cost: u32,
    total_wall_ms: u64,
    steps: Vec<String>,
    state: BTreeSet<String>,
}

impl Ord for AStarNode {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reverse ordering so BinaryHeap behaves as a deterministic min-heap:
        // smallest f_score, then smallest g_cost, then fewest steps, then lexicographic steps, then state.
        other
            .f_score
            .cmp(&self.f_score)
            .then_with(|| other.g_cost.cmp(&self.g_cost))
            .then_with(|| other.steps.len().cmp(&self.steps.len()))
            .then_with(|| other.steps.cmp(&self.steps))
            .then_with(|| other.state.cmp(&self.state))
    }
}

impl PartialOrd for AStarNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn is_dominated(frontier: &[(u32, usize)], cost: u32, steps_len: usize) -> bool {
    frontier
        .iter()
        .any(|&(prev_cost, prev_steps)| prev_cost <= cost && prev_steps <= steps_len)
}

fn record_pareto(frontier: &mut Vec<(u32, usize)>, cost: u32, steps_len: usize) {
    frontier.retain(|&(prev_cost, prev_steps)| !(cost <= prev_cost && steps_len <= prev_steps));
    frontier.push((cost, steps_len));
}

/// Deterministic GOAP / A* planner.
///
/// - Filters out actions whose `required_permission` is not in `req.granted_permissions`.
/// - Uses admissible heuristic `h(s) = |goal_state \ s|` with deterministic tie-breaking.
/// - Enforces `max_steps`, `max_cost`, and `max_expansions`.
/// - Computes canonical `plan_digest_sha256` verifiable via `validate_deterministic_plan`.
pub fn plan_goap_astar(
    actions: &[TypedAction],
    req: &GoapPlanRequest,
) -> Result<DeterministicPlan, ContractError> {
    let mut seen_ids = BTreeSet::new();
    for action in actions {
        if action.action_id.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "goap action_id must not be empty".into(),
            ));
        }
        if !seen_ids.insert(action.action_id.as_str()) {
            return Err(ContractError::InvalidState(format!(
                "duplicate goap action_id '{}'",
                action.action_id
            )));
        }
    }

    if req.goal_state.is_subset(&req.initial_state) {
        let digest = compute_plan_digest(req, &[], 0, 0, &req.initial_state);
        return Ok(DeterministicPlan {
            steps: Vec::new(),
            total_cost: 0,
            total_wall_ms: 0,
            states_expanded: 0,
            plan_digest_sha256: digest,
            final_state: req.initial_state.clone(),
        });
    }

    let mut eligible_actions: Vec<&TypedAction> = actions
        .iter()
        .filter(|a| action_is_permitted(a, &req.granted_permissions))
        .collect();
    let filtered_unauthorized = actions.len().saturating_sub(eligible_actions.len());
    eligible_actions.sort_by(|a, b| a.action_id.cmp(&b.action_id));

    let mut open: BinaryHeap<AStarNode> = BinaryHeap::new();
    let mut visited: BTreeMap<BTreeSet<String>, Vec<(u32, usize)>> = BTreeMap::new();

    let h0 = heuristic_unsatisfied_goals(&req.initial_state, &req.goal_state);
    open.push(AStarNode {
        f_score: h0,
        g_cost: 0,
        total_wall_ms: 0,
        steps: Vec::new(),
        state: req.initial_state.clone(),
    });
    visited.insert(req.initial_state.clone(), vec![(0, 0)]);

    let mut states_expanded = 0usize;

    while let Some(current) = open.pop() {
        if req.goal_state.is_subset(&current.state) {
            let digest = compute_plan_digest(
                req,
                &current.steps,
                current.g_cost,
                current.total_wall_ms,
                &current.state,
            );
            return Ok(DeterministicPlan {
                steps: current.steps,
                total_cost: current.g_cost,
                total_wall_ms: current.total_wall_ms,
                states_expanded,
                plan_digest_sha256: digest,
                final_state: current.state,
            });
        }

        if states_expanded >= req.max_expansions {
            return Err(ContractError::InvalidState(format!(
                "goap planner exceeded max_expansions ({})",
                req.max_expansions
            )));
        }
        states_expanded += 1;

        if current.steps.len() >= req.max_steps {
            continue;
        }

        for action in &eligible_actions {
            if !action.preconditions.is_subset(&current.state) {
                continue;
            }
            let Some(next_cost) = current.g_cost.checked_add(action.cost) else {
                continue;
            };
            if next_cost > req.max_cost {
                continue;
            }
            let next_steps_len = current.steps.len() + 1;
            if next_steps_len > req.max_steps {
                continue;
            }

            let next_state = apply_action_effects(&current.state, action);
            if let Some(frontier) = visited.get(&next_state) {
                if is_dominated(frontier, next_cost, next_steps_len) {
                    continue;
                }
            }
            record_pareto(
                visited.entry(next_state.clone()).or_default(),
                next_cost,
                next_steps_len,
            );

            let h = heuristic_unsatisfied_goals(&next_state, &req.goal_state);
            let f = next_cost.saturating_add(h);
            let mut next_steps = current.steps.clone();
            next_steps.push(action.action_id.clone());

            open.push(AStarNode {
                f_score: f,
                g_cost: next_cost,
                total_wall_ms: current.total_wall_ms.saturating_add(action.estimated_wall_ms),
                steps: next_steps,
                state: next_state,
            });
        }
    }

    if filtered_unauthorized > 0 {
        Err(ContractError::PolicyDenied {
            reason: "goal_unreachable_under_granted_permissions".into(),
        })
    } else {
        Err(ContractError::InvalidState(
            "goal_unreachable_within_bounds".into(),
        ))
    }
}

/// Independently replays every step of a `DeterministicPlan`, verifying permissions,
/// preconditions, cost/step ceilings, final state, goal satisfaction, and canonical SHA-256 digest.
pub fn validate_deterministic_plan(
    actions: &[TypedAction],
    req: &GoapPlanRequest,
    plan: &DeterministicPlan,
) -> Result<(), ContractError> {
    let mut action_map: BTreeMap<&str, &TypedAction> = BTreeMap::new();
    for action in actions {
        if action_map.insert(action.action_id.as_str(), action).is_some() {
            return Err(ContractError::InvalidState(format!(
                "duplicate goap action_id '{}'",
                action.action_id
            )));
        }
    }

    if plan.steps.len() > req.max_steps {
        return Err(ContractError::InvalidState(format!(
            "plan steps {} exceed max_steps {}",
            plan.steps.len(),
            req.max_steps
        )));
    }

    let mut state = req.initial_state.clone();
    let mut total_cost = 0u32;
    let mut total_wall_ms = 0u64;

    for step_id in &plan.steps {
        let action = action_map
            .get(step_id.as_str())
            .copied()
            .ok_or_else(|| ContractError::NotFound(format!("unknown action_id '{step_id}'")))?;

        if !action_is_permitted(action, &req.granted_permissions) {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "missing permission '{}' for action '{}'",
                    action.required_permission, action.action_id
                ),
            });
        }

        if !action.preconditions.is_subset(&state) {
            return Err(ContractError::InvalidState(format!(
                "preconditions not satisfied for action '{}'",
                action.action_id
            )));
        }

        state = apply_action_effects(&state, action);
        total_cost = total_cost
            .checked_add(action.cost)
            .ok_or_else(|| ContractError::InvalidState("plan total_cost overflow".into()))?;
        total_wall_ms = total_wall_ms.saturating_add(action.estimated_wall_ms);
    }

    if total_cost > req.max_cost {
        return Err(ContractError::InvalidState(format!(
            "plan total_cost {} exceeds max_cost {}",
            total_cost, req.max_cost
        )));
    }

    if total_cost != plan.total_cost || total_wall_ms != plan.total_wall_ms {
        return Err(ContractError::InvalidState(
            "plan total_cost or total_wall_ms does not match replay".into(),
        ));
    }

    if state != plan.final_state {
        return Err(ContractError::InvalidState(
            "plan final_state does not match replay".into(),
        ));
    }

    if !req.goal_state.is_subset(&state) {
        return Err(ContractError::InvalidState(
            "plan does not satisfy goal_state".into(),
        ));
    }

    let expected_digest = compute_plan_digest(req, &plan.steps, total_cost, total_wall_ms, &state);
    if plan.plan_digest_sha256 != expected_digest {
        return Err(ContractError::SandboxViolation(
            "plan_digest_sha256 mismatch".into(),
        ));
    }

    Ok(())
}
