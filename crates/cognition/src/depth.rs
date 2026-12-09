//! Increment D pure goal reasoning: Goal Conflict Resolution (`COG-03`) and
//! Knowledge-Gap Detection & Abstention (`COG-07`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledGoalItem {
    pub goal_id: String,
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub priority: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalConflict {
    pub goal_a: String,
    pub goal_b: String,
    pub reason: String,
    pub recommended_winner: Option<String>,
    pub needs_owner_tiebreak: bool,
}

/// Detects overlapping deadline windows and either recommends the higher-priority goal or asks the
/// owner for a tie-break when priorities are equal (`COG-03`).
pub fn detect_goal_conflicts(items: &[ScheduledGoalItem]) -> Vec<GoalConflict> {
    let mut sorted: Vec<&ScheduledGoalItem> = items.iter().collect();
    sorted.sort_by_key(|g| (g.start_ms, g.goal_id.as_str()));

    let mut conflicts = Vec::new();
    for i in 0..sorted.len() {
        for j in (i + 1)..sorted.len() {
            if sorted[j].start_ms >= sorted[i].end_ms {
                break;
            }
            let a = sorted[i];
            let b = sorted[j];
            let (winner, tie) = if a.priority > b.priority {
                (Some(a.goal_id.clone()), false)
            } else if b.priority > a.priority {
                (Some(b.goal_id.clone()), false)
            } else {
                (None, true)
            };
            conflicts.push(GoalConflict {
                goal_a: a.goal_id.clone(),
                goal_b: b.goal_id.clone(),
                reason: format!("overlapping window '{}' vs '{}'", a.title, b.title),
                recommended_winner: winner,
                needs_owner_tiebreak: tie,
            });
        }
    }
    conflicts
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeGapReport {
    pub missing_keys: Vec<String>,
    pub abstain: bool,
}

/// Identifies missing required planning inputs and sets `abstain = true` rather than fabricating (`COG-07`).
pub fn detect_knowledge_gaps(
    required_keys: &[&str],
    provided: &BTreeMap<String, String>,
) -> KnowledgeGapReport {
    let missing_keys: Vec<String> = required_keys
        .iter()
        .filter(|&&k| provided.get(k).is_none_or(|v| v.trim().is_empty()))
        .map(|&k| k.to_string())
        .collect();
    let abstain = !missing_keys.is_empty();
    KnowledgeGapReport {
        missing_keys,
        abstain,
    }
}
