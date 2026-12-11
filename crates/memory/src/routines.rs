//! Routines + responsibilities as versioned, reviewable records
//! (Phase 3 slice A, migration 0018).
//!
//! Design (see also `migrations/0018_routines_responsibilities.sql`):
//!
//! * Two tables, not one unified table: routines and responsibilities share a
//!   definition shape (one validation function) but have different state
//!   machines and CHECK constraints, and only routines have fixture tests
//!   and run history. The existing schema convention is one table per entity.
//! * A routine is a versioned record. Edit snapshots the prior version into
//!   `routine_versions` and returns the record to `draft`: an edited routine
//!   must be fixture-tested again before it can be scheduled. Nothing is
//!   ever auto-activated: activation requires a passing fixture test AND an
//!   explicit owner POST to `/activate`.
//! * Lifecycle (routines): `draft -> tested -> scheduled -> paused ->
//!   scheduled`, with `disabled` and soft-`deleted` as terminal states.
//!   Lifecycle (responsibilities): `draft -> active -> paused ->
//!   completed/disabled/deleted`.
//! * Six-point confirmation (reference research: Grok Bot): a structured
//!   create is REJECTED (422, nothing persisted) unless all six points are
//!   recorded -- owner, schedule+timezone (or event trigger), input sources,
//!   expected result, approval boundary, missing-source behaviour (typed
//!   stale-data policy, default `fail`). The only path that creates an
//!   incomplete record is the `Automate` thread-send draft, which is born
//!   `draft` with its gaps listed in `validation_notes` and can never
//!   activate until edited complete and fixture-tested.
//! * Typed stale-data / missed-execution policy per record, defaulting to
//!   fail-and-report: a missed run is reported, never silently caught up
//!   with stale data.
//! * Fixture test: the bounded fixture supplies current inputs for
//!   `FIXTURE_SOURCES` only (`calendar`, `email`, `files` are known sources
//!   but are NOT in the fixture, so a routine needing them fails its fixture
//!   test honestly). A fixture test records a run and moves `draft -> tested`
//!   only on a full pass. No side effects: no notifications, no artifacts,
//!   no external calls.
//! * Manual runs stay queued. Scheduled task briefings require a separate
//!   version-bound activation and a local delivery receipt. Only queued
//!   runs can be cancelled.
//! * Responsibilities execute NOTHING in this slice. Their views carry
//!   `execution_wired: false` and activation only records the owner-approved
//!   `active` state; scheduling/execution wiring is a later slice.
//! * Time: server time only (callers pass `now_ms` from the server clock;
//!   the API layer uses `clock_or_system_ms(None)`). Schedules are 5-field
//!   cron + IANA timezone; next-run computation parses TZif zone files
//!   (dependency-free: no chrono/cron crate in the lockfile) and steps
//!   minute-by-minute in local time, so DST is honoured. Search is bounded
//!   to 366 days; a schedule with no run inside that window is rejected.

mod task_briefing;
mod responsibility_followup;
pub use responsibility_followup::ResponsibilityFollowupActivation;
pub use task_briefing::TaskBriefingActivation;

use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::{workspace_ui::ConversationMessageView, DurableStore};

/// Sources a routine or responsibility may read from. Closed list: an
/// unknown source is an ambiguous definition and is rejected at create.
pub const KNOWN_SOURCES: &[&str] = &[
    "memory",
    "inbox",
    "artifacts",
    "goals",
    "tasks",
    "threads",
    "notifications",
    "calendar",
    "email",
    "files",
];

/// Sources the bounded fixture test can supply current inputs for.
/// `calendar`, `email`, and `files` are known sources but are NOT in the
/// fixture: a routine that needs one of them fails its fixture test with an
/// explicit note instead of pretending the input was available.
pub const FIXTURE_SOURCES: &[&str] = &[
    "memory",
    "inbox",
    "artifacts",
    "goals",
    "tasks",
    "threads",
    "notifications",
];

/// The seven consequential actions (reference research: Grok Bot) that a
/// routine must declare an approval boundary for when it touches them.
pub const CONSEQUENTIAL_ACTIONS: &[&str] = &[
    "send",
    "publish",
    "purchase",
    "delete",
    "permission_change",
    "production_change",
    "accept_terms",
];

/// Typed stale-data / no-data policy. `fail` (default) means: report the
/// failure instead of using old data. Never silently use stale data.
pub const STALE_DATA_POLICIES: &[&str] = &["fail", "use_stale_labelled", "use_cached"];

/// Missed-execution / catch-up policy. `report` (default) means: a missed
/// run is reported, never silently caught up.
pub const MISSED_EXECUTION_POLICIES: &[&str] = &["report", "catch_up"];

fn storage(error: rusqlite::Error) -> ContractError {
    ContractError::Storage(error.to_string())
}

fn invalid(message: String) -> ContractError {
    ContractError::InvalidState(message)
}

fn check_definition_version(expected: Option<i64>, current: i64) -> Result<(), ContractError> {
    match expected {
        Some(expected) if expected != current => Err(invalid(format!(
            "definition changed: expected version {expected}, current version {current}"
        ))),
        _ => Ok(()),
    }
}

/// Trigger of a routine or responsibility: a clock schedule (cron +
/// IANA timezone) or a local event (`source` + `event` + optional filter).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RoutineTrigger {
    Schedule { schedule: String, timezone: String },
    Event {
        source: String,
        event: String,
        filter: Option<String>,
    },
}

/// Per-routine resource budget (Pi-derived caps; the degradation ladder that
/// enforces them belongs to the Phase 3 slice B executor).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoutineBudget {
    pub max_runs_per_day: u32,
    pub max_minutes_per_run: u32,
    pub max_actions_per_run: u32,
}

impl Default for RoutineBudget {
    fn default() -> Self {
        Self {
            max_runs_per_day: 10,
            max_minutes_per_run: 30,
            max_actions_per_run: 20,
        }
    }
}

fn default_owner() -> String {
    "owner".to_string()
}

fn default_stale_data_policy() -> String {
    "fail".to_string()
}

fn default_missed_execution_policy() -> String {
    "report".to_string()
}

/// The structured definition shared by routines and responsibilities.
/// Optional fields are `None` only on incomplete drafts (created by the
/// `Automate` thread-send path); the structured create/edit endpoints reject
/// any definition for which `validate_definition` returns problems.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoutineDefinition {
    pub title: String,
    pub objective: String,
    pub scope: String,
    #[serde(default = "default_owner")]
    pub owner: String,
    pub trigger: Option<RoutineTrigger>,
    #[serde(default)]
    pub allowed_sources: Vec<String>,
    pub approval_boundary: Option<String>,
    pub expected_output: Option<String>,
    #[serde(default)]
    pub budget: RoutineBudget,
    pub success_condition: Option<String>,
    pub stop_condition: Option<String>,
    #[serde(default = "default_stale_data_policy")]
    pub stale_data_policy: String,
    #[serde(default = "default_missed_execution_policy")]
    pub missed_execution_policy: String,
    #[serde(default)]
    pub requires_approval_for: Vec<String>,
}

impl RoutineDefinition {
    /// An empty definition (used for `Automate` drafts, filled in by the
    /// caller with the message objective and thread scope).
    pub fn empty_draft(title: String, objective: String, scope: String) -> Self {
        Self {
            title,
            objective,
            scope,
            owner: default_owner(),
            trigger: None,
            allowed_sources: Vec::new(),
            approval_boundary: None,
            expected_output: None,
            budget: RoutineBudget::default(),
            success_condition: None,
            stop_condition: None,
            stale_data_policy: default_stale_data_policy(),
            missed_execution_policy: default_missed_execution_policy(),
            requires_approval_for: Vec::new(),
        }
    }
}

/// One item of the test-run checklist (reference research: Grok Bot
/// test-run checklist). Stored with every fixture-test run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixtureChecklistItem {
    pub name: String,
    pub passed: bool,
    pub note: String,
}

/// Current view of a routine (the live row; prior versions live in
/// `routine_versions` as snapshots of this same shape).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineView {
    pub routine_id: String,
    pub title: String,
    pub objective: String,
    pub scope: String,
    pub owner: String,
    pub trigger: Option<RoutineTrigger>,
    pub allowed_sources: Vec<String>,
    pub approval_boundary: Option<String>,
    pub expected_output: Option<String>,
    pub budget: RoutineBudget,
    pub success_condition: Option<String>,
    pub stop_condition: Option<String>,
    pub stale_data_policy: String,
    pub missed_execution_policy: String,
    pub requires_approval_for: Vec<String>,
    pub state: String,
    pub paused_from: Option<String>,
    pub version: i64,
    pub definition_complete: bool,
    pub validation_notes: Vec<String>,
    pub fixture_test_passed: bool,
    pub fixture_tested_at_ms: Option<i64>,
    pub next_run_ms: Option<i64>,
    pub last_run_ms: Option<i64>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

impl RoutineView {
    pub fn definition(&self) -> RoutineDefinition {
        RoutineDefinition {
            title: self.title.clone(),
            objective: self.objective.clone(),
            scope: self.scope.clone(),
            owner: self.owner.clone(),
            trigger: self.trigger.clone(),
            allowed_sources: self.allowed_sources.clone(),
            approval_boundary: self.approval_boundary.clone(),
            expected_output: self.expected_output.clone(),
            budget: self.budget.clone(),
            success_condition: self.success_condition.clone(),
            stop_condition: self.stop_condition.clone(),
            stale_data_policy: self.stale_data_policy.clone(),
            missed_execution_policy: self.missed_execution_policy.clone(),
            requires_approval_for: self.requires_approval_for.clone(),
        }
    }
}

/// One prior version of a routine: the full record snapshot as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineVersionView {
    pub routine_id: String,
    pub version: i64,
    pub snapshot: RoutineView,
    pub created_at_ms: i64,
}

/// One recorded run of a routine (fixture test or manual run-now in this
/// slice; scheduled runs once the slice B executor exists).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineRunView {
    pub run_id: String,
    pub routine_id: String,
    pub trigger: String,
    pub state: String,
    pub checklist: Vec<FixtureChecklistItem>,
    pub outcome_note: String,
    pub started_at_ms: i64,
    pub finished_at_ms: Option<i64>,
    pub created_at_ms: i64,
}

/// Current view of a responsibility. Same definition shape as a routine;
/// `execution_wired` is always `false` in this slice: a responsibility
/// records an ongoing delegation, it executes nothing yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResponsibilityView {
    pub responsibility_id: String,
    pub title: String,
    pub objective: String,
    pub scope: String,
    pub owner: String,
    pub trigger: Option<RoutineTrigger>,
    pub allowed_sources: Vec<String>,
    pub approval_boundary: Option<String>,
    pub expected_output: Option<String>,
    pub budget: RoutineBudget,
    pub success_condition: Option<String>,
    pub stop_condition: Option<String>,
    pub stale_data_policy: String,
    pub missed_execution_policy: String,
    pub requires_approval_for: Vec<String>,
    pub state: String,
    pub paused_from: Option<String>,
    pub version: i64,
    pub definition_complete: bool,
    pub validation_notes: Vec<String>,
    /// True only for an active or paused explicitly granted local follow-up.
    pub execution_wired: bool,
    pub next_run_ms: Option<i64>,
    pub last_run_ms: Option<i64>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

impl ResponsibilityView {
    pub fn definition(&self) -> RoutineDefinition {
        RoutineDefinition {
            title: self.title.clone(),
            objective: self.objective.clone(),
            scope: self.scope.clone(),
            owner: self.owner.clone(),
            trigger: self.trigger.clone(),
            allowed_sources: self.allowed_sources.clone(),
            approval_boundary: self.approval_boundary.clone(),
            expected_output: self.expected_output.clone(),
            budget: self.budget.clone(),
            success_condition: self.success_condition.clone(),
            stop_condition: self.stop_condition.clone(),
            stale_data_policy: self.stale_data_policy.clone(),
            missed_execution_policy: self.missed_execution_policy.clone(),
            requires_approval_for: self.requires_approval_for.clone(),
        }
    }
}

/// One prior version of a responsibility.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResponsibilityVersionView {
    pub responsibility_id: String,
    pub version: i64,
    pub snapshot: ResponsibilityView,
    pub created_at_ms: i64,
}

/// Dry-run validation report: no state change, no run recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationReport {
    pub record_id: String,
    pub kind: String,
    pub valid: bool,
    pub validation_errors: Vec<String>,
    pub checklist: Vec<FixtureChecklistItem>,
    pub next_run_ms: Option<i64>,
}

/// Fixture-test report: a run was recorded; the routine moved to `tested`
/// only on a full pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixtureTestReport {
    pub routine: RoutineView,
    pub passed: bool,
    pub checklist: Vec<FixtureChecklistItem>,
    pub run: RoutineRunView,
    pub next_run_ms: Option<i64>,
}

/// Delete receipt: the record is soft-deleted (state `deleted`); versions
/// and runs are retained for audit, never hard-deleted in this slice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletionReceipt {
    pub record_id: String,
    pub kind: String,
    pub deleted_at_ms: i64,
    pub versions_retained: i64,
    pub runs_retained: i64,
    pub note: String,
}

fn non_empty(value: &str) -> bool {
    !value.trim().is_empty()
}

/// Six-point confirmation + budget/policy sanity. Returns every problem
/// found; empty means the definition is complete and unambiguous. Used by
/// both the structured create/edit endpoints (reject on any problem) and the
/// `Automate` draft path (records the problems in `validation_notes`).
pub fn validate_definition(def: &RoutineDefinition) -> Vec<String> {
    let mut problems: Vec<String> = Vec::new();
    if !non_empty(&def.owner) {
        problems.push("owner is missing: a routine must name its owning agent".to_string());
    }
    if !non_empty(&def.title) {
        problems.push("title is missing: a routine needs a short human-readable title".to_string());
    }
    if !non_empty(&def.objective) {
        problems.push("objective is missing: a routine must state what it is for".to_string());
    }
    if !non_empty(&def.scope) {
        problems.push("scope is missing: a routine must state its scope (e.g. personal, work)".to_string());
    }
    match &def.trigger {
        None => problems.push(
            "trigger is missing: a routine needs a schedule (cron + timezone) or an event trigger (source + event)"
                .to_string(),
        ),
        Some(RoutineTrigger::Schedule { schedule, timezone }) => {
            match parse_cron(schedule) {
                Ok(cron) => match TzInfo::load(timezone) {
                    Ok(tz) => {
                        // Satisfiability over a 4-year window from a leap-year
                        // Jan 1 (2024-01-01T00:00:00Z), so Feb 29 schedules
                        // pass while a truly impossible schedule (Feb 30)
                        // still fails.
                        let leap_anchor_ms: i64 = 1_704_067_200_000;
                        if next_run_within(&cron, &tz, leap_anchor_ms, 4 * 366 * 24 * 60)
                            .is_none()
                        {
                            problems.push(format!(
                                "schedule '{schedule}' in timezone '{timezone}' has no upcoming run within 4 years"
                            ));
                        }
                    }
                    Err(e) => problems.push(format!("timezone is unknown: {e}")),
                },
                Err(e) => problems.push(format!("schedule does not parse: {e}")),
            }
        }
        Some(RoutineTrigger::Event {
            source,
            event,
            ..
        }) => {
            if !non_empty(source) {
                problems.push("event trigger source is missing".to_string());
            } else if !KNOWN_SOURCES.contains(&source.as_str()) {
                problems.push(format!(
                    "event trigger source '{source}' is not a known source (known: {})",
                    KNOWN_SOURCES.join(", ")
                ));
            }
            if !non_empty(event) {
                problems.push("event trigger event name is missing".to_string());
            }
        }
    }
    if def.allowed_sources.is_empty() {
        problems.push("allowed_sources is empty: a routine must declare at least one input source".to_string());
    }
    for source in &def.allowed_sources {
        if !KNOWN_SOURCES.contains(&source.as_str()) {
            problems.push(format!(
                "allowed_sources contains unknown source '{source}' (known: {})",
                KNOWN_SOURCES.join(", ")
            ));
        }
    }
    match &def.approval_boundary {
        None => problems.push(
            "approval_boundary is missing: a routine must declare its approval boundary (what it may do without asking, and what needs approval)".to_string(),
        ),
        Some(boundary) if !non_empty(boundary) => {
            problems.push("approval_boundary is empty: a routine must declare its approval boundary".to_string())
        }
        _ => {}
    }
    if !def.expected_output.as_deref().map(non_empty).unwrap_or(false) {
        problems.push("expected_output is missing: a routine must state its expected result".to_string());
    }
    if !def.success_condition.as_deref().map(non_empty).unwrap_or(false) {
        problems.push("success_condition is missing: a routine must state how success is recognised".to_string());
    }
    if !def.stop_condition.as_deref().map(non_empty).unwrap_or(false) {
        problems.push("stop_condition is missing: a routine must state when it stops".to_string());
    }
    if def.budget.max_runs_per_day == 0 || def.budget.max_runs_per_day > 100 {
        problems.push(format!(
            "budget.max_runs_per_day must be 1..=100, got {}",
            def.budget.max_runs_per_day
        ));
    }
    if def.budget.max_minutes_per_run == 0 || def.budget.max_minutes_per_run > 480 {
        problems.push(format!(
            "budget.max_minutes_per_run must be 1..=480, got {}",
            def.budget.max_minutes_per_run
        ));
    }
    if def.budget.max_actions_per_run > 1000 {
        problems.push(format!(
            "budget.max_actions_per_run must be 0..=1000, got {}",
            def.budget.max_actions_per_run
        ));
    }
    if !STALE_DATA_POLICIES.contains(&def.stale_data_policy.as_str()) {
        problems.push(format!(
            "stale_data_policy '{}' is not a known policy (known: {})",
            def.stale_data_policy,
            STALE_DATA_POLICIES.join(", ")
        ));
    }
    if !MISSED_EXECUTION_POLICIES.contains(&def.missed_execution_policy.as_str()) {
        problems.push(format!(
            "missed_execution_policy '{}' is not a known policy (known: {})",
            def.missed_execution_policy,
            MISSED_EXECUTION_POLICIES.join(", ")
        ));
    }
    for action in &def.requires_approval_for {
        if !CONSEQUENTIAL_ACTIONS.contains(&action.as_str()) {
            problems.push(format!(
                "requires_approval_for contains unknown action '{action}' (known: {})",
                CONSEQUENTIAL_ACTIONS.join(", ")
            ));
        }
    }
    problems
}

/// The test-run checklist, evaluated against the bounded fixture. All five
/// items must pass for the fixture test to pass. The `stops_at_approval_point`
/// item passes when the routine declares at least one consequential action
/// needing approval, or its approval boundary explicitly says the routine is
/// read-only / has no consequential actions.
pub fn fixture_checklist(def: &RoutineDefinition) -> Vec<FixtureChecklistItem> {
    let mut items: Vec<FixtureChecklistItem> = Vec::new();
    let missing_sources: Vec<&String> = def
        .allowed_sources
        .iter()
        .filter(|s| !FIXTURE_SOURCES.contains(&s.as_str()))
        .collect();
    items.push(FixtureChecklistItem {
        name: "inputs_current".to_string(),
        passed: missing_sources.is_empty(),
        note: if missing_sources.is_empty() {
            "the bounded fixture supplies current inputs for every allowed source".to_string()
        } else {
            format!(
                "the bounded fixture cannot supply current inputs for: {}; the routine needs a real source for these before it can be trusted on a schedule",
                missing_sources
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<&str>>()
                    .join(", ")
            )
        },
    });
    items.push(FixtureChecklistItem {
        name: "output_format_declared".to_string(),
        passed: def.expected_output.as_deref().map(non_empty).unwrap_or(false),
        note: "expected_output states the required result format".to_string(),
    });
    items.push(FixtureChecklistItem {
        name: "audit_trail_per_action".to_string(),
        passed: def.approval_boundary.as_deref().map(non_empty).unwrap_or(false),
        note: "approval_boundary is declared, so every action has a recorded boundary to audit against".to_string(),
    });
    let boundary = def.approval_boundary.clone().unwrap_or_default().to_ascii_lowercase();
    let stops_at_approval = !def.requires_approval_for.is_empty()
        || boundary.contains("read-only")
        || boundary.contains("read only")
        || boundary.contains("no consequential actions");
    items.push(FixtureChecklistItem {
        name: "stops_at_approval_point".to_string(),
        passed: stops_at_approval,
        note: if stops_at_approval {
            "the routine declares which consequential actions need approval (or is explicitly read-only)".to_string()
        } else {
            "no consequential action is declared in requires_approval_for and the approval boundary does not say the routine is read-only; declare the actions or state read-only".to_string()
        },
    });
    items.push(FixtureChecklistItem {
        name: "failure_states_explicit".to_string(),
        passed: def.stop_condition.as_deref().map(non_empty).unwrap_or(false)
            && STALE_DATA_POLICIES.contains(&def.stale_data_policy.as_str()),
        note: "stop_condition is declared and a typed stale-data policy is recorded".to_string(),
    });
    items
}

/// Next scheduled run for a schedule trigger, from server `now_ms`.
/// Event triggers have no next run (`None`). Errors when the schedule has
/// no upcoming run within 366 days.
pub fn routine_next_run_ms(
    def: &RoutineDefinition,
    now_ms: i64,
) -> Result<Option<i64>, ContractError> {
    match &def.trigger {
        None => Ok(None),
        Some(RoutineTrigger::Event { .. }) => Ok(None),
        Some(RoutineTrigger::Schedule { schedule, timezone }) => {
            let cron = parse_cron(schedule).map_err(invalid)?;
            let tz = TzInfo::load(timezone).map_err(invalid)?;
            next_run_after(&cron, &tz, now_ms).ok_or_else(|| {
                invalid(format!(
                    "schedule '{schedule}' in timezone '{timezone}' has no upcoming run within 366 days"
                ))
            }).map(Some)
        }
    }
}

// --- Cron + timezone (dependency-free) -------------------------------------

/// A parsed 5-field cron schedule: minute hour day-of-month month
/// day-of-week. Supports `*`, lists (`1,15`), ranges (`9-17`), steps
/// (`*/15`, `9-17/2`), and month / day-of-week names (`jan`, `mon`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronSchedule {
    minutes: [bool; 60],
    hours: [bool; 24],
    days_of_month: [bool; 32],
    months: [bool; 13],
    days_of_week: [bool; 7],
    dom_restricted: bool,
    dow_restricted: bool,
}

fn parse_cron_number(token: &str, names: &[&str], name_base: u32) -> Result<u32, String> {
    if let Ok(n) = token.parse::<u32>() {
        return Ok(n);
    }
    let lower = token.to_ascii_lowercase();
    for (idx, name) in names.iter().enumerate() {
        if *name == lower {
            return Ok(idx as u32 + name_base);
        }
    }
    Err(format!("'{token}' is not a number or known name"))
}

fn parse_cron_field(
    field: &str,
    min: u32,
    max: u32,
    names: &[&str],
    name_base: u32,
    sunday_seven: bool,
) -> Result<Vec<bool>, String> {
    let mut out = vec![false; (max + 1) as usize];
    if field.trim().is_empty() {
        return Err("cron field is empty".to_string());
    }
    for part in field.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => {
                let step: u32 = s
                    .parse()
                    .map_err(|_| format!("bad cron step '{s}' in '{part}'"))?;
                if step == 0 {
                    return Err(format!("cron step must be >= 1 in '{part}'"));
                }
                (r, step)
            }
            None => (part, 1),
        };
        let (lo, hi) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            let a = parse_cron_number(a, names, name_base)?;
            let b = parse_cron_number(b, names, name_base)?;
            (a, b)
        } else {
            let n = parse_cron_number(range, names, name_base)?;
            (n, n)
        };
        if lo > hi {
            return Err(format!("cron range '{range}' is reversed"));
        }
        if lo < min || hi > max {
            return Err(format!(
                "cron value in '{part}' is out of range {min}..={max}"
            ));
        }
        let mut v = lo;
        while v <= hi {
            if v as usize >= out.len() {
                return Err(format!("cron value {v} is out of range"));
            }
            out[v as usize] = true;
            match v.checked_add(step) {
                Some(next) => v = next,
                None => break,
            }
            if step == 0 {
                break;
            }
        }
    }
    // Day-of-week 7 is Sunday in cron; fold it onto 0.
    if sunday_seven && out.len() > 7 && out[7] {
        out[0] = true;
    }
    Ok(out)
}

const MONTH_NAMES: &[&str] = &[
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const DOW_NAMES: &[&str] = &["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// Parse a 5-field cron expression. `Err` carries a human-readable reason;
/// the structured create endpoint surfaces it as a 422.
pub fn parse_cron(expr: &str) -> Result<CronSchedule, String> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(format!(
            "expected 5 cron fields (minute hour day-of-month month day-of-week), got {} in '{expr}'",
            fields.len()
        ));
    }
    let minutes = parse_cron_field(fields[0], 0, 59, &[], 0, false)?;
    let hours = parse_cron_field(fields[1], 0, 23, &[], 0, false)?;
    let dom = parse_cron_field(fields[2], 1, 31, &[], 0, false)?;
    let months = parse_cron_field(fields[3], 1, 12, MONTH_NAMES, 1, false)?;
    let dow = parse_cron_field(fields[4], 0, 7, DOW_NAMES, 0, true)?;
    let mut cron = CronSchedule {
        minutes: [false; 60],
        hours: [false; 24],
        days_of_month: [false; 32],
        months: [false; 13],
        days_of_week: [false; 7],
        dom_restricted: fields[2] != "*",
        dow_restricted: fields[4] != "*",
    };
    for (i, on) in minutes.iter().enumerate() {
        cron.minutes[i] = *on;
    }
    for (i, on) in hours.iter().enumerate() {
        cron.hours[i] = *on;
    }
    for (i, on) in dom.iter().enumerate() {
        cron.days_of_month[i] = *on;
    }
    for (i, on) in months.iter().enumerate() {
        cron.months[i] = *on;
    }
    for i in 0..7 {
        cron.days_of_week[i] = dow[i];
    }
    Ok(cron)
}

impl CronSchedule {
    /// Standard cron day rule: when both day-of-month and day-of-week are
    /// restricted, a day matches if EITHER matches; when only one is
    /// restricted, that one governs; when neither is, every day matches.
    pub fn matches(&self, minute: u32, hour: u32, dom: u32, month: u32, dow: u32) -> bool {
        if minute as usize >= 60 || hour as usize >= 24 {
            return false;
        }
        if !self.minutes[minute as usize] || !self.hours[hour as usize] {
            return false;
        }
        if month as usize >= 13 || !self.months[month as usize] {
            return false;
        }
        let dom_match = (dom as usize) < 32 && self.days_of_month[dom as usize];
        let dow_match = (dow as usize) < 7 && self.days_of_week[dow as usize];
        match (self.dom_restricted, self.dow_restricted) {
            (true, true) => dom_match || dow_match,
            (true, false) => dom_match,
            (false, true) => dow_match,
            (false, false) => true,
        }
    }
}

/// Civil date/time in a timezone (month/day/hour/minute are 1-based where
/// applicable; `weekday` is 0 = Sunday).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub weekday: u32,
}

/// Howard Hinnant's civil-from-days algorithm (public domain).
pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn civil_from_unix(secs: i64) -> Civil {
    let days = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    Civil {
        year,
        month,
        day,
        hour: (secs_of_day / 3600) as u32,
        minute: ((secs_of_day % 3600) / 60) as u32,
        second: (secs_of_day % 60) as u32,
        // 1970-01-01 was a Thursday; weekday 0 = Sunday.
        weekday: (days + 4).rem_euclid(7) as u32,
    }
}

/// Minimal TZif reader (RFC 8536): transitions + local-time types only.
/// Reads `/usr/share/zoneinfo/<name>`; parses the 64-bit v2/v3 block when
/// present, otherwise the v1 block. The POSIX TZ footer is ignored: for
/// times past the last transition the last type is used, which is correct
/// for the 366-day search horizon (zone files carry transitions to 2037+).
#[derive(Debug, Clone)]
pub struct TzInfo {
    /// (UTC seconds, type index), sorted ascending.
    transitions: Vec<(i64, usize)>,
    /// (UTC offset seconds, is DST) per type.
    types: Vec<(i32, bool)>,
}

fn read_u32_be(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn read_i32_be(bytes: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn read_i64_be(bytes: &[u8], at: usize) -> Option<i64> {
    Some(i64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

fn read_counts(bytes: &[u8], at: usize) -> Option<(usize, usize, usize, usize, usize, usize)> {
    Some((
        read_u32_be(bytes, at)? as usize,
        read_u32_be(bytes, at + 4)? as usize,
        read_u32_be(bytes, at + 8)? as usize,
        read_u32_be(bytes, at + 12)? as usize,
        read_u32_be(bytes, at + 16)? as usize,
        read_u32_be(bytes, at + 20)? as usize,
    ))
}

impl TzInfo {
    /// Load and validate an IANA timezone name. Rejects absolute paths,
    /// `..` traversal, backslashes, and names with no zone file.
    pub fn load(name: &str) -> Result<TzInfo, String> {
        if name.is_empty() || name.len() > 128 {
            return Err(format!("timezone '{name}' is not a valid IANA name"));
        }
        if name.starts_with('/')
            || name.contains("..")
            || name.contains('\\')
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '.' | '/'))
        {
            return Err(format!("timezone '{name}' is not a valid IANA name"));
        }
        let path = format!("/usr/share/zoneinfo/{name}");
        let bytes = std::fs::read(&path)
            .map_err(|_| format!("unknown timezone '{name}' (no zone file at {path})"))?;
        Self::parse(&bytes).ok_or_else(|| format!("zone file for '{name}' is not a valid TZif file"))
    }

    fn parse(bytes: &[u8]) -> Option<TzInfo> {
        if bytes.len() < 44 || &bytes[0..4] != b"TZif" {
            return None;
        }
        let version = bytes[4];
        let (_isutcnt, _isstdcnt, leapcnt, timecnt, typecnt, charcnt) = read_counts(bytes, 20)?;
        // Size of the v1 data block, to skip it for v2/v3 files.
        let v1_size =
            timecnt * 5 + typecnt * 6 + charcnt + leapcnt * 8 + _isstdcnt + _isutcnt;
        let (transitions, types) = if version == 0 {
            Self::parse_block(bytes, 44, timecnt, typecnt, false)?
        } else {
            let v2_header = 44 + v1_size;
            if bytes.len() < v2_header + 44 || &bytes[v2_header..v2_header + 4] != b"TZif" {
                return None;
            }
            let (_, _, _, timecnt2, typecnt2, _) = read_counts(bytes, v2_header + 20)?;
            Self::parse_block(bytes, v2_header + 44, timecnt2, typecnt2, true)?
        };
        Some(TzInfo {
            transitions,
            types,
        })
    }

    fn parse_block(
        bytes: &[u8],
        at: usize,
        timecnt: usize,
        typecnt: usize,
        wide: bool,
    ) -> Option<(Vec<(i64, usize)>, Vec<(i32, bool)>)> {
        let mut transitions: Vec<(i64, usize)> = Vec::with_capacity(timecnt);
        let mut cursor = at;
        for _ in 0..timecnt {
            let t = if wide {
                read_i64_be(bytes, cursor)?
            } else {
                read_i32_be(bytes, cursor)? as i64
            };
            cursor += if wide { 8 } else { 4 };
            transitions.push((t, 0));
        }
        for i in 0..timecnt {
            let idx = *bytes.get(cursor + i)? as usize;
            transitions[i].1 = idx;
        }
        cursor += timecnt;
        let mut types: Vec<(i32, bool)> = Vec::with_capacity(typecnt);
        for _ in 0..typecnt {
            let offset = read_i32_be(bytes, cursor)?;
            let isdst = bytes.get(cursor + 4).copied().unwrap_or(0) != 0;
            types.push((offset, isdst));
            cursor += 6;
        }
        if types.is_empty() {
            return None;
        }
        Some((transitions, types))
    }

    /// UTC offset in seconds at a UTC instant (binary search over
    /// transitions). Before the first transition the first transition's type
    /// is used; after the last, the last type.
    pub fn offset_at(&self, utc_secs: i64) -> i32 {
        if self.transitions.is_empty() {
            return self.types.first().map(|t| t.0).unwrap_or(0);
        }
        let idx = self
            .transitions
            .partition_point(|(t, _)| *t <= utc_secs);
        let type_idx = if idx == 0 {
            self.transitions[0].1
        } else {
            self.transitions[idx - 1].1
        };
        self.types.get(type_idx).map(|t| t.0).unwrap_or(0)
    }

    /// Choose the first occurrence of midnight, or the first instant after
    /// a forward transition that skips it.
    pub(crate) fn start_of_local_day_ms(&self, local_day: i64) -> Option<i64> {
        let midnight = local_day * 86_400;
        let candidates = self.types.iter().filter_map(|&(offset, _)| {
            let utc = midnight - i64::from(offset);
            (self.offset_at(utc) == offset).then_some(utc)
        });
        let skips = self.transitions.iter().filter_map(|&(utc, _)| {
            if utc.abs_diff(midnight) > 2 * 86_400 {
                return None;
            }
            let before = utc - 1 + i64::from(self.offset_at(utc - 1));
            let after = utc + i64::from(self.offset_at(utc));
            (before < midnight && after >= midnight).then_some(utc)
        });
        candidates.chain(skips).min()?.checked_mul(1_000)
    }

    /// Resolve a local wall clock using all actual zone offsets. A fold selects
    /// its earlier/later UTC instant; a gap shifts to the transition instant
    /// only when explicitly requested. No guessed UTC fallback.
    pub(crate) fn resolve_wall_seconds(
        &self, wall: i64, shift_forward: bool, second_occurrence: bool,
    ) -> Option<i64> {
        let candidates = self.types.iter().filter_map(|&(offset, _)| {
            let utc = wall.checked_sub(i64::from(offset))?;
            (self.offset_at(utc) == offset).then_some(utc)
        });
        let chosen = if second_occurrence { candidates.max() } else { candidates.min() };
        if chosen.is_some() || !shift_forward {
            return chosen;
        }
        self.transitions.iter().filter_map(|&(utc, _)| {
            if utc.abs_diff(wall) > 2 * 86_400 { return None; }
            let prev = utc.checked_sub(1)?;
            let before = prev.checked_add(i64::from(self.offset_at(prev)))?;
            let after = utc.checked_add(i64::from(self.offset_at(utc)))?;
            (before < wall && wall < after).then_some(utc)
        }).min()
    }

    /// UTC instant as civil time in this zone.
    pub fn utc_to_civil(&self, utc_secs: i64) -> Civil {
        civil_from_unix(utc_secs + i64::from(self.offset_at(utc_secs)))
    }
}

/// First cron match strictly after `from_ms`, as UTC milliseconds.
/// Steps minute-by-minute in local time (so DST transitions are honoured:
/// a nonexistent local time never matches; an ambiguous one may match
/// twice). Bounded to 366 days; `None` means no run in that window.
pub fn next_run_after(cron: &CronSchedule, tz: &TzInfo, from_ms: i64) -> Option<i64> {
    next_run_within(cron, tz, from_ms, 366 * 24 * 60)
}

/// Same search with an explicit minute-step bound (used by validation,
/// which checks satisfiability over a 4-year window from a leap-year Jan 1
/// so Feb 29 schedules pass while truly impossible schedules fail).
pub fn next_run_within(
    cron: &CronSchedule,
    tz: &TzInfo,
    from_ms: i64,
    max_steps: i64,
) -> Option<i64> {
    let start_minute = from_ms.div_euclid(60_000) + 1;
    let mut step: i64 = 0;
    while step < max_steps {
        let minute_ms = (start_minute + step) * 60_000;
        let civil = tz.utc_to_civil(minute_ms / 1000);
        if cron.matches(
            civil.minute,
            civil.hour,
            civil.day,
            civil.month,
            civil.weekday,
        ) {
            return Some(minute_ms);
        }
        step += 1;
    }
    None
}

// --- Store: row mapping ----------------------------------------------------

const ROUTINE_COLUMNS: &str = "routine_id, title, objective, scope, owner, trigger_kind, schedule, timezone, event_source, event_name, event_filter, allowed_sources, approval_boundary, expected_output, budget_json, success_condition, stop_condition, stale_data_policy, missed_execution_policy, requires_approval_for, state, paused_from, version, definition_complete, validation_notes, fixture_test_passed, fixture_tested_at_ms, next_run_ms, last_run_ms, created_at_ms, updated_at_ms";

const RESPONSIBILITY_COLUMNS: &str = "responsibility_id, title, objective, scope, owner, trigger_kind, schedule, timezone, event_source, event_name, event_filter, allowed_sources, approval_boundary, expected_output, budget_json, success_condition, stop_condition, stale_data_policy, missed_execution_policy, requires_approval_for, state, paused_from, version, definition_complete, validation_notes, next_run_ms, last_run_ms, created_at_ms, updated_at_ms";

fn trigger_from_row(
    trigger_kind: Option<String>,
    schedule: Option<String>,
    timezone: Option<String>,
    event_source: Option<String>,
    event_name: Option<String>,
    event_filter: Option<String>,
) -> Option<RoutineTrigger> {
    match trigger_kind.as_deref() {
        Some("schedule") => match (schedule, timezone) {
            (Some(s), Some(t)) => Some(RoutineTrigger::Schedule {
                schedule: s,
                timezone: t,
            }),
            _ => None,
        },
        Some("event") => match (event_source, event_name) {
            (Some(source), Some(event)) => Some(RoutineTrigger::Event {
                source,
                event,
                filter: event_filter,
            }),
            _ => None,
        },
        _ => None,
    }
}

fn routine_view_from_row(row: &Row) -> rusqlite::Result<RoutineView> {
    let trigger = trigger_from_row(
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
    );
    let allowed_sources: Vec<String> =
        serde_json::from_str(&row.get::<_, String>(11)?).unwrap_or_default();
    let budget: RoutineBudget =
        serde_json::from_str(&row.get::<_, String>(14)?).unwrap_or_default();
    let requires_approval_for: Vec<String> =
        serde_json::from_str(&row.get::<_, String>(19)?).unwrap_or_default();
    let validation_notes: Vec<String> =
        serde_json::from_str(&row.get::<_, String>(24)?).unwrap_or_default();
    Ok(RoutineView {
        routine_id: row.get(0)?,
        title: row.get(1)?,
        objective: row.get(2)?,
        scope: row.get(3)?,
        owner: row.get(4)?,
        trigger,
        allowed_sources,
        approval_boundary: row.get(12)?,
        expected_output: row.get(13)?,
        budget,
        success_condition: row.get(15)?,
        stop_condition: row.get(16)?,
        stale_data_policy: row.get(17)?,
        missed_execution_policy: row.get(18)?,
        requires_approval_for,
        state: row.get(20)?,
        paused_from: row.get(21)?,
        version: row.get(22)?,
        definition_complete: row.get::<_, i64>(23)? != 0,
        validation_notes,
        fixture_test_passed: row.get::<_, i64>(25)? != 0,
        fixture_tested_at_ms: row.get(26)?,
        next_run_ms: row.get(27)?,
        last_run_ms: row.get(28)?,
        created_at_ms: row.get(29)?,
        updated_at_ms: row.get(30)?,
    })
}

fn responsibility_view_from_row(row: &Row) -> rusqlite::Result<ResponsibilityView> {
    let trigger = trigger_from_row(
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
    );
    let allowed_sources: Vec<String> =
        serde_json::from_str(&row.get::<_, String>(11)?).unwrap_or_default();
    let budget: RoutineBudget =
        serde_json::from_str(&row.get::<_, String>(14)?).unwrap_or_default();
    let requires_approval_for: Vec<String> =
        serde_json::from_str(&row.get::<_, String>(19)?).unwrap_or_default();
    let validation_notes: Vec<String> =
        serde_json::from_str(&row.get::<_, String>(24)?).unwrap_or_default();
    Ok(ResponsibilityView {
        responsibility_id: row.get(0)?,
        title: row.get(1)?,
        objective: row.get(2)?,
        scope: row.get(3)?,
        owner: row.get(4)?,
        trigger,
        allowed_sources,
        approval_boundary: row.get(12)?,
        expected_output: row.get(13)?,
        budget,
        success_condition: row.get(15)?,
        stop_condition: row.get(16)?,
        stale_data_policy: row.get(17)?,
        missed_execution_policy: row.get(18)?,
        requires_approval_for,
        state: row.get(20)?,
        paused_from: row.get(21)?,
        version: row.get(22)?,
        definition_complete: row.get::<_, i64>(23)? != 0,
        validation_notes,
        // Responsibilities execute nothing in this slice; see module docs.
        execution_wired: false,
        next_run_ms: row.get(25)?,
        last_run_ms: row.get(26)?,
        created_at_ms: row.get(27)?,
        updated_at_ms: row.get(28)?,
    })
}

fn routine_run_from_row(row: &Row) -> rusqlite::Result<RoutineRunView> {
    let checklist: Vec<FixtureChecklistItem> =
        serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or_default();
    Ok(RoutineRunView {
        run_id: row.get(0)?,
        routine_id: row.get(1)?,
        trigger: row.get(2)?,
        state: row.get(3)?,
        checklist,
        outcome_note: row.get(5)?,
        started_at_ms: row.get(6)?,
        finished_at_ms: row.get(7)?,
        created_at_ms: row.get(8)?,
    })
}

fn trigger_columns(def: &RoutineDefinition) -> (Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>) {
    match &def.trigger {
        None => (None, None, None, None, None, None),
        Some(RoutineTrigger::Schedule { schedule, timezone }) => (
            Some("schedule".to_string()),
            Some(schedule.clone()),
            Some(timezone.clone()),
            None,
            None,
            None,
        ),
        Some(RoutineTrigger::Event {
            source,
            event,
            filter,
        }) => (
            Some("event".to_string()),
            None,
            None,
            Some(source.clone()),
            Some(event.clone()),
            filter.clone(),
        ),
    }
}

fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "[]".to_string())
}

// --- Store: routines -------------------------------------------------------

impl DurableStore {
    /// Structured create: strict six-point validation. Any problem rejects
    /// the create (422) and persists nothing; a routine is never
    /// auto-activated (it is born `draft`).
    pub fn create_routine(
        &mut self,
        def: &RoutineDefinition,
        now_ms: i64,
    ) -> Result<RoutineView, ContractError> {
        self.ensure_storage_writable()?;
        let problems = validate_definition(def);
        if !problems.is_empty() {
            return Err(invalid(format!(
                "routine definition is incomplete or ambiguous and was not created: {}",
                problems.join("; ")
            )));
        }
        let next_run_ms = routine_next_run_ms(def, now_ms)?;
        let routine_id = self.next_id("routine", now_ms, &def.title);
        self.insert_routine_row(&routine_id, def, "draft", true, &[], next_run_ms, now_ms)?;
        self.get_routine(&routine_id)
    }

    fn insert_routine_row(
        &self,
        routine_id: &str,
        def: &RoutineDefinition,
        state: &str,
        definition_complete: bool,
        validation_notes: &[String],
        next_run_ms: Option<i64>,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        let (trigger_kind, schedule, timezone, event_source, event_name, event_filter) =
            trigger_columns(def);
        self.conn
            .execute(
                "INSERT INTO routines (
                    routine_id, title, objective, scope, owner, trigger_kind, schedule,
                    timezone, event_source, event_name, event_filter, allowed_sources,
                    approval_boundary, expected_output, budget_json, success_condition,
                    stop_condition, stale_data_policy, missed_execution_policy,
                    requires_approval_for, state, paused_from, version,
                    definition_complete, validation_notes, fixture_test_passed,
                    fixture_tested_at_ms, next_run_ms, last_run_ms, created_at_ms,
                    updated_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                           ?15, ?16, ?17, ?18, ?19, ?20, ?21, NULL, 1, ?22, ?23, 0, NULL,
                           ?24, NULL, ?25, ?25)",
                params![
                    routine_id,
                    def.title,
                    def.objective,
                    def.scope,
                    def.owner,
                    trigger_kind,
                    schedule,
                    timezone,
                    event_source,
                    event_name,
                    event_filter,
                    json(&def.allowed_sources),
                    def.approval_boundary,
                    def.expected_output,
                    json(&def.budget),
                    def.success_condition,
                    def.stop_condition,
                    def.stale_data_policy,
                    def.missed_execution_policy,
                    json(&def.requires_approval_for),
                    state,
                    if definition_complete { 1 } else { 0 },
                    json(&validation_notes),
                    next_run_ms,
                    now_ms,
                ],
            )
            .map_err(storage)?;
        Ok(())
    }

    pub fn get_routine(&self, routine_id: &str) -> Result<RoutineView, ContractError> {
        self.conn
            .query_row(
                &format!("SELECT {ROUTINE_COLUMNS} FROM routines WHERE routine_id = ?1"),
                [routine_id],
                routine_view_from_row,
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("routine {routine_id}")))
    }

    /// Lists routines, newest-updated first. Deleted records are excluded
    /// unless `state` is explicitly `"deleted"`.
    pub fn list_routines(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<RoutineView>, ContractError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let (sql, param): (String, String) = match state {
            Some(s) => (
                format!("SELECT {ROUTINE_COLUMNS} FROM routines WHERE state = ?1 ORDER BY updated_at_ms DESC, routine_id ASC LIMIT ?2"),
                s.to_string(),
            ),
            None => (
                format!("SELECT {ROUTINE_COLUMNS} FROM routines WHERE state <> 'deleted' ORDER BY updated_at_ms DESC, routine_id ASC LIMIT ?1"),
                String::new(),
            ),
        };
        let mut stmt = self.conn.prepare(&sql).map_err(storage)?;
        let rows = if state.is_some() {
            stmt.query_map(params![param, limit as i64], routine_view_from_row)
        } else {
            stmt.query_map([limit as i64], routine_view_from_row)
        }
        .map_err(storage)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(storage)?;
        Ok(rows)
    }

    /// Dry-run validation: no state change, no run recorded. Reports the
    /// definition problems, the fixture checklist as it would evaluate, and
    /// the next scheduled run.
    pub fn validate_routine(
        &self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<ValidationReport, ContractError> {
        let view = self.get_routine(routine_id)?;
        let def = view.definition();
        let problems = validate_definition(&def);
        let checklist = fixture_checklist(&def);
        let next_run_ms = routine_next_run_ms(&def, now_ms).ok().flatten();
        Ok(ValidationReport {
            record_id: routine_id.to_string(),
            kind: "routine".to_string(),
            valid: problems.is_empty(),
            validation_errors: problems,
            checklist,
            next_run_ms,
        })
    }

    /// Fixture test against the bounded fixture (no side effects). Records a
    /// run either way. On a full pass the routine moves `draft -> tested`;
    /// on any failure it stays `draft`. Requires state `draft` or `tested`.
    pub fn test_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<FixtureTestReport, ContractError> {
        self.ensure_storage_writable()?;
        let run_id = self.next_id("run", now_ms, &format!("{routine_id}:fixture_test"));
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let view = self.get_routine(routine_id)?;
        if view.state != "draft" && view.state != "tested" {
            return Err(invalid(format!(
                "routine {routine_id} cannot be fixture-tested from state '{}' (test from draft or tested)",
                view.state
            )));
        }
        let def = view.definition();
        let problems = validate_definition(&def);
        if !problems.is_empty() {
            return Err(invalid(format!(
                "routine {routine_id} definition is incomplete or ambiguous; fix it before testing: {}",
                problems.join("; ")
            )));
        }
        let checklist = fixture_checklist(&def);
        let passed = checklist.iter().all(|item| item.passed);
        let outcome_note = if passed {
            "fixture test passed: all checklist items passed against the bounded fixture; no side effects were performed".to_string()
        } else {
            let failed: Vec<&str> = checklist
                .iter()
                .filter(|item| !item.passed)
                .map(|item| item.name.as_str())
                .collect();
            format!(
                "fixture test failed on: {}; no side effects were performed",
                failed.join(", ")
            )
        };
        let run = self.record_routine_run(
            &run_id,
            routine_id,
            "fixture_test",
            if passed { "succeeded" } else { "failed" },
            &checklist,
            &outcome_note,
            now_ms,
        )?;
        let next_run_ms = routine_next_run_ms(&def, now_ms)?;
        if passed {
            self.conn
                .execute(
                    "UPDATE routines SET state = 'tested', fixture_test_passed = 1, fixture_tested_at_ms = ?1, updated_at_ms = ?1 WHERE routine_id = ?2",
                    params![now_ms, routine_id],
                )
                .map_err(storage)?;
        } else {
            self.conn
                .execute(
                    "UPDATE routines SET fixture_test_passed = 0, updated_at_ms = ?1 WHERE routine_id = ?2",
                    params![now_ms, routine_id],
                )
                .map_err(storage)?;
        }
        let routine = self.get_routine(routine_id)?;
        tx.commit().map_err(storage)?;
        Ok(FixtureTestReport {
            routine,
            passed,
            checklist,
            run,
            next_run_ms,
        })
    }

    /// Explicit owner activation: `tested -> scheduled` only, and only with
    /// a passing fixture test on record. This is the sole path onto a
    /// schedule; nothing auto-activates.
    pub fn activate_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<RoutineView, ContractError> {
        self.ensure_storage_writable()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let view = self.get_routine(routine_id)?;
        if view.state != "tested" {
            return Err(invalid(format!(
                "routine {routine_id} cannot be activated from state '{}': activate only from 'tested' after a passing fixture test (run the fixture test first)",
                view.state
            )));
        }
        if !view.fixture_test_passed {
            return Err(invalid(format!(
                "routine {routine_id} has no passing fixture test on record; run the fixture test before activating"
            )));
        }
        let next_run_ms = routine_next_run_ms(&view.definition(), now_ms)?;
        self.conn
            .execute(
                "UPDATE routines SET state = 'scheduled', next_run_ms = ?1, updated_at_ms = ?2 WHERE routine_id = ?3",
                params![next_run_ms, now_ms, routine_id],
            )
            .map_err(storage)?;
        let result = self.get_routine(routine_id)?;
        tx.commit().map_err(storage)?;
        Ok(result)
    }

    pub fn pause_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<RoutineView, ContractError> {
        self.ensure_storage_writable()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let view = self.get_routine(routine_id)?;
        if view.state != "tested" && view.state != "scheduled" {
            return Err(invalid(format!(
                "routine {routine_id} cannot be paused from state '{}' (pause from tested or scheduled)",
                view.state
            )));
        }
        self.conn
            .execute(
                "UPDATE routines SET state = 'paused', paused_from = ?1, updated_at_ms = ?2 WHERE routine_id = ?3",
                params![view.state, now_ms, routine_id],
            )
            .map_err(storage)?;
        let result = self.get_routine(routine_id)?;
        tx.commit().map_err(storage)?;
        Ok(result)
    }

    pub fn resume_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<RoutineView, ContractError> {
        self.ensure_storage_writable()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let view = self.get_routine(routine_id)?;
        if view.state != "paused" {
            return Err(invalid(format!(
                "routine {routine_id} cannot be resumed from state '{}' (resume from paused)",
                view.state
            )));
        }
        let target = match view.paused_from.as_deref() {
            Some("tested") => "tested".to_string(),
            Some("scheduled") => "scheduled".to_string(),
            _ => {
                if view.fixture_test_passed {
                    "scheduled".to_string()
                } else {
                    "tested".to_string()
                }
            }
        };
        // A granted scheduler owns its persisted cursor, including an overdue
        // occurrence. Resume lets the tick apply the owner's missed-run policy.
        let has_cursor = self.current_schema_version()? >= 19 && tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM routine_task_briefings WHERE routine_id=?1 AND version=?2)",
            params![routine_id,view.version], |r| r.get::<_,bool>(0),
        ).map_err(storage)?;
        let next_run_ms = if target == "scheduled" && !has_cursor {
            routine_next_run_ms(&view.definition(), now_ms)?
        } else {
            view.next_run_ms
        };
        self.conn
            .execute(
                "UPDATE routines SET state = ?1, paused_from = NULL, next_run_ms = ?2, updated_at_ms = ?3 WHERE routine_id = ?4",
                params![target, next_run_ms, now_ms, routine_id],
            )
            .map_err(storage)?;
        let result = self.get_routine(routine_id)?;
        tx.commit().map_err(storage)?;
        Ok(result)
    }

    /// Edit replaces the definition wholesale: the prior version is
    /// snapshotted into `routine_versions`, the version increments, and the
    /// record returns to `draft` (re-test required before scheduling).
    pub fn edit_routine(
        &mut self,
        routine_id: &str,
        def: &RoutineDefinition,
        expected_version: Option<i64>,
        now_ms: i64,
    ) -> Result<RoutineView, ContractError> {
        self.ensure_storage_writable()?;
        // Read the live row on this connection while the write reservation is held.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let current = self.get_routine(routine_id)?;
        check_definition_version(expected_version, current.version)?;
        if !matches!(current.state.as_str(), "draft" | "tested" | "scheduled" | "paused") {
            return Err(invalid(format!(
                "routine {routine_id} cannot be edited from state '{}'",
                current.state
            )));
        }
        let problems = validate_definition(def);
        if !problems.is_empty() {
            return Err(invalid(format!(
                "edited routine definition is incomplete or ambiguous and was not saved: {}",
                problems.join("; ")
            )));
        }
        let next_run_ms = routine_next_run_ms(def, now_ms)?;
        let snapshot = serde_json::to_string(&current)
            .map_err(|e| ContractError::Storage(format!("snapshot routine: {e}")))?;
        // A failed edit from older builds may have left a snapshot at the live version.
        tx
            .execute(
                "INSERT INTO routine_versions (routine_id, version, snapshot_json, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (routine_id, version) DO UPDATE SET
                     snapshot_json = excluded.snapshot_json, created_at_ms = excluded.created_at_ms",
                params![routine_id, current.version, snapshot, now_ms],
            )
            .map_err(storage)?;
        let (trigger_kind, schedule, timezone, event_source, event_name, event_filter) =
            trigger_columns(def);
        tx
            .execute(
                "UPDATE routines SET title = ?1, objective = ?2, scope = ?3, owner = ?4,
                 trigger_kind = ?5, schedule = ?6, timezone = ?7, event_source = ?8,
                 event_name = ?9, event_filter = ?10, allowed_sources = ?11,
                 approval_boundary = ?12, expected_output = ?13, budget_json = ?14,
                 success_condition = ?15, stop_condition = ?16, stale_data_policy = ?17,
                 missed_execution_policy = ?18, requires_approval_for = ?19,
                 state = 'draft', paused_from = NULL, version = version + 1,
                 definition_complete = 1, validation_notes = '[]',
                 fixture_test_passed = 0, fixture_tested_at_ms = NULL,
                 next_run_ms = ?20, updated_at_ms = ?21
                 WHERE routine_id = ?22",
                params![
                    def.title,
                    def.objective,
                    def.scope,
                    def.owner,
                    trigger_kind,
                    schedule,
                    timezone,
                    event_source,
                    event_name,
                    event_filter,
                    json(&def.allowed_sources),
                    def.approval_boundary,
                    def.expected_output,
                    json(&def.budget),
                    def.success_condition,
                    def.stop_condition,
                    def.stale_data_policy,
                    def.missed_execution_policy,
                    json(&def.requires_approval_for),
                    next_run_ms,
                    now_ms,
                    routine_id,
                ],
            )
            .map_err(storage)?;
        let edited = self.get_routine(routine_id)?;
        tx.commit().map_err(storage)?;
        Ok(edited)
    }

    /// Version list: the current version first, then prior snapshots newest
    /// first. Every edit is retained; nothing is dropped.
    pub fn list_routine_versions(
        &self,
        routine_id: &str,
    ) -> Result<Vec<RoutineVersionView>, ContractError> {
        let current = self.get_routine(routine_id)?;
        let current_updated = current.updated_at_ms;
        let live_version = current.version;
        let mut out = vec![RoutineVersionView {
            routine_id: routine_id.to_string(),
            version: current.version,
            snapshot: current,
            created_at_ms: current_updated,
        }];
        let mut stmt = self
            .conn
            .prepare(
                "SELECT version, snapshot_json, created_at_ms FROM routine_versions
                 WHERE routine_id = ?1 AND version < ?2 ORDER BY version DESC",
            )
            .map_err(storage)?;
        let rows = stmt
            .query_map(params![routine_id, live_version], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        for (version, snapshot_json, created_at_ms) in rows {
            let snapshot: RoutineView = serde_json::from_str(&snapshot_json)
                .map_err(|e| ContractError::Storage(format!("bad version snapshot: {e}")))?;
            out.push(RoutineVersionView {
                routine_id: routine_id.to_string(),
                version,
                snapshot,
                created_at_ms,
            });
        }
        Ok(out)
    }

    /// Manual trigger. Requires a `scheduled` routine (activation is the
    /// approval for manual runs too). Records a `queued` run: no executor
    /// exists in this slice, so a queued run means "recorded, no work
    /// performed". The routine itself is unchanged apart from `updated_at_ms`.
    pub fn run_routine_now(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<RoutineRunView, ContractError> {
        self.ensure_storage_writable()?;
        let view = self.get_routine(routine_id)?;
        if view.state != "scheduled" {
            return Err(invalid(format!(
                "routine {routine_id} cannot be run now from state '{}' (run-now requires a scheduled routine)",
                view.state
            )));
        }
        let run_id = self.next_id("run", now_ms, &format!("{routine_id}:manual"));
        let run = self.record_routine_run(
            &run_id,
            routine_id,
            "manual",
            "queued",
            &[],
            "manual run recorded; manual occurrences have no execution grant",
            now_ms,
        )?;
        self.conn
            .execute(
                "UPDATE routines SET updated_at_ms = ?1 WHERE routine_id = ?2",
                params![now_ms, routine_id],
            )
            .map_err(storage)?;
        Ok(run)
    }

    pub fn list_routine_runs(
        &self,
        routine_id: &str,
        limit: usize,
    ) -> Result<Vec<RoutineRunView>, ContractError> {
        self.get_routine(routine_id)?;
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT run_id, routine_id, trigger, state, checklist_json, outcome_note, started_at_ms, finished_at_ms, created_at_ms
                 FROM routine_runs WHERE routine_id = ?1 ORDER BY started_at_ms DESC, run_id ASC LIMIT ?2",
            )
            .map_err(storage)?;
        let rows = stmt
            .query_map(params![routine_id, limit as i64], routine_run_from_row)
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(rows)
    }

    /// Cancel only before delivery. The write reservation serializes with
    /// the local consumer so a late cancellation cannot rewrite its receipt.
    pub fn cancel_routine_run(
        &mut self,
        routine_id: &str,
        run_id: &str,
        now_ms: i64,
    ) -> Result<RoutineRunView, ContractError> {
        self.ensure_storage_writable()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let run = self
            .conn
            .query_row(
                "SELECT run_id, routine_id, trigger, state, checklist_json, outcome_note, started_at_ms, finished_at_ms, created_at_ms
                 FROM routine_runs WHERE run_id = ?1 AND routine_id = ?2",
                params![run_id, routine_id],
                routine_run_from_row,
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| {
                ContractError::NotFound(format!("run {run_id} for routine {routine_id}"))
            })?;
        if run.state != "queued" {
            return Err(invalid(format!(
                "run {run_id} cannot be cancelled from state '{}' (only queued runs can be cancelled)",
                run.state
            )));
        }
        self.conn
            .execute(
                "UPDATE routine_runs SET state = 'cancelled', outcome_note='Cancelled by owner', finished_at_ms = ?1 WHERE run_id = ?2",
                params![now_ms, run_id],
            )
            .map_err(storage)?;
        let result = self.conn
            .query_row(
                "SELECT run_id, routine_id, trigger, state, checklist_json, outcome_note, started_at_ms, finished_at_ms, created_at_ms
                 FROM routine_runs WHERE run_id = ?1",
                [run_id],
                routine_run_from_row,
            )
            .map_err(storage)?;
        tx.commit().map_err(storage)?;
        Ok(result)
    }

    pub fn disable_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<RoutineView, ContractError> {
        self.ensure_storage_writable()?;
        let view = self.get_routine(routine_id)?;
        if !matches!(view.state.as_str(), "draft" | "tested" | "scheduled" | "paused") {
            return Err(invalid(format!(
                "routine {routine_id} cannot be disabled from state '{}'",
                view.state
            )));
        }
        self.conn
            .execute(
                "UPDATE routines SET state = 'disabled', updated_at_ms = ?1 WHERE routine_id = ?2",
                params![now_ms, routine_id],
            )
            .map_err(storage)?;
        self.get_routine(routine_id)
    }

    /// Soft delete under the retention policy: the record moves to `deleted`
    /// and its versions + runs are retained for audit (nothing is
    /// hard-deleted). Returns a receipt with the retained counts.
    pub fn delete_routine(
        &mut self,
        routine_id: &str,
        now_ms: i64,
    ) -> Result<DeletionReceipt, ContractError> {
        self.ensure_storage_writable()?;
        let view = self.get_routine(routine_id)?;
        if view.state == "deleted" {
            return Err(invalid(format!("routine {routine_id} is already deleted")));
        }
        self.conn
            .execute(
                "UPDATE routines SET state = 'deleted', updated_at_ms = ?1 WHERE routine_id = ?2",
                params![now_ms, routine_id],
            )
            .map_err(storage)?;
        let versions_retained: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM routine_versions WHERE routine_id = ?1 AND version < ?2",
                params![routine_id, view.version],
                |r| r.get::<_, i64>(0),
            )
            .map_err(storage)?
            + 1;
        let runs_retained: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM routine_runs WHERE routine_id = ?1",
                [routine_id],
                |r| r.get::<_, i64>(0),
            )
            .map_err(storage)?;
        Ok(DeletionReceipt {
            record_id: routine_id.to_string(),
            kind: "routine".to_string(),
            deleted_at_ms: now_ms,
            versions_retained,
            runs_retained,
            note: "soft-deleted: the record, its prior versions, and its run history are retained for audit; nothing was hard-deleted".to_string(),
        })
    }

    fn record_routine_run(
        &self,
        run_id: &str,
        routine_id: &str,
        trigger: &str,
        state: &str,
        checklist: &[FixtureChecklistItem],
        outcome_note: &str,
        now_ms: i64,
    ) -> Result<RoutineRunView, ContractError> {
        let finished = if state == "queued" { None } else { Some(now_ms) };
        self.conn
            .execute(
                "INSERT INTO routine_runs (run_id, routine_id, trigger, state, checklist_json, outcome_note, started_at_ms, finished_at_ms, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?7)",
                params![
                    run_id,
                    routine_id,
                    trigger,
                    state,
                    json(&checklist),
                    outcome_note,
                    now_ms,
                    finished,
                ],
            )
            .map_err(storage)?;
        self.conn
            .query_row(
                "SELECT run_id, routine_id, trigger, state, checklist_json, outcome_note, started_at_ms, finished_at_ms, created_at_ms
                 FROM routine_runs WHERE run_id = ?1",
                [run_id],
                routine_run_from_row,
            )
            .map_err(storage)
    }

    /// Atomically creates an owner message and incomplete routine draft, or
    /// replays the original IDs for the same thread, scope, key and content.
    pub fn send_automate_draft(
        &mut self,
        thread_id: &str,
        content: &str,
        idempotency_key: &str,
        now_ms: i64,
    ) -> Result<(ConversationMessageView, String, bool), ContractError> {
        self.ensure_storage_writable()?;
        if idempotency_key.trim().is_empty() {
            return Err(invalid("idempotency_key must not be empty".to_string()));
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let thread = self.get_thread(thread_id)?;
        self.ensure_thread_send_tables()?;
        let conflict = || ContractError::ConflictingRequestId {
            request_id: idempotency_key.into(),
        };
        let has_task_send: bool = tx.query_row(
            "SELECT EXISTS (
                 SELECT 1 FROM thread_send_idempotency i
                 JOIN conversation_messages m ON m.message_id = i.message_id
                 JOIN goals g ON g.goal_id = i.goal_id
                 WHERE i.thread_id = ?1 AND i.idempotency_key = ?2
                   AND m.thread_id = ?1 AND g.scope = ?3
             )",
            params![thread_id, idempotency_key, thread.scope],
            |r| r.get(0),
        ).map_err(storage)?;
        if has_task_send {
            return Err(conflict());
        }
        let content_digest = sha256_hex(content.as_bytes());
        let receipt: Option<(String, String, String)> = tx.query_row(
            "SELECT message_id, routine_id, content_sha256 FROM automate_draft_sends
             WHERE thread_id = ?1 AND scope = ?2 AND idempotency_key = ?3",
            params![thread_id, thread.scope, idempotency_key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ).optional().map_err(storage)?;
        if let Some((message_id, routine_id, original_digest)) = receipt {
            let message = self.get_thread_message(&message_id)?;
            if original_digest != content_digest || message.content != content {
                return Err(conflict());
            }
            return Ok((message, routine_id, true));
        }

        if content.trim().is_empty() {
            return Err(invalid("thread message content must not be empty".to_string()));
        }
        let title: String = content
            .lines()
            .next()
            .unwrap_or("Automate draft")
            .trim()
            .chars()
            .take(80)
            .collect();
        let title = if title.is_empty() {
            "Automate draft".to_string()
        } else {
            title
        };
        // Distinct connections can receive different keys with the same clock.
        let (message_id, routine_id): (String, String) = tx.query_row(
            "SELECT 'msg-' || lower(hex(randomblob(16))),
                    'routine-' || lower(hex(randomblob(16)))",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).map_err(storage)?;
        let def = RoutineDefinition::empty_draft(title, content.trim().to_string(), thread.scope);
        let problems = validate_definition(&def);
        tx.execute(
            "INSERT INTO conversation_messages
             (message_id, thread_id, role, content, model_id, created_at_ms)
             VALUES (?1, ?2, 'owner', ?3, NULL, ?4)",
            params![message_id, thread_id, content, now_ms],
        ).map_err(storage)?;
        self.insert_routine_row(&routine_id, &def, "draft", false, &problems, None, now_ms)?;
        tx.execute(
            "INSERT INTO automate_draft_sends
             (thread_id, scope, idempotency_key, message_id, routine_id, content_sha256)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![thread_id, def.scope, idempotency_key, message_id, routine_id, content_digest],
        ).map_err(storage)?;
        let message = self.get_thread_message(&message_id)?;
        tx.commit().map_err(storage)?;
        Ok((message, routine_id, false))
    }
}

// --- Store: responsibilities ----------------------------------------------
//
// Same definition shape and six-point validation as routines, but a
// different state machine (draft -> active -> paused -> completed/disabled)
// and NO execution in this slice: no fixture test, no run-now, no runs.
// Activation records the owner-approved `active` state only; the view
// carries `execution_wired: false` and the API says so honestly.

impl DurableStore {
    pub fn create_responsibility(
        &mut self,
        def: &RoutineDefinition,
        now_ms: i64,
    ) -> Result<ResponsibilityView, ContractError> {
        self.ensure_storage_writable()?;
        let problems = validate_definition(def);
        if !problems.is_empty() {
            return Err(invalid(format!(
                "responsibility definition is incomplete or ambiguous and was not created: {}",
                problems.join("; ")
            )));
        }
        let next_run_ms = routine_next_run_ms(def, now_ms)?;
        let responsibility_id = self.next_id("resp", now_ms, &def.title);
        let (trigger_kind, schedule, timezone, event_source, event_name, event_filter) =
            trigger_columns(def);
        self.conn
            .execute(
                "INSERT INTO responsibilities (
                    responsibility_id, title, objective, scope, owner, trigger_kind,
                    schedule, timezone, event_source, event_name, event_filter,
                    allowed_sources, approval_boundary, expected_output, budget_json,
                    success_condition, stop_condition, stale_data_policy,
                    missed_execution_policy, requires_approval_for, state,
                    paused_from, version, definition_complete, validation_notes,
                    next_run_ms, last_run_ms, created_at_ms, updated_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
                           ?14, ?15, ?16, ?17, ?18, ?19, ?20, 'draft', NULL, 1, 1,
                           '[]', ?21, NULL, ?22, ?22)",
                params![
                    responsibility_id,
                    def.title,
                    def.objective,
                    def.scope,
                    def.owner,
                    trigger_kind,
                    schedule,
                    timezone,
                    event_source,
                    event_name,
                    event_filter,
                    json(&def.allowed_sources),
                    def.approval_boundary,
                    def.expected_output,
                    json(&def.budget),
                    def.success_condition,
                    def.stop_condition,
                    def.stale_data_policy,
                    def.missed_execution_policy,
                    json(&def.requires_approval_for),
                    next_run_ms,
                    now_ms,
                ],
            )
            .map_err(storage)?;
        self.get_responsibility(&responsibility_id)
    }

    pub fn get_responsibility(
        &self,
        responsibility_id: &str,
    ) -> Result<ResponsibilityView, ContractError> {
        let mut view = self.conn
            .query_row(
                &format!(
                    "SELECT {RESPONSIBILITY_COLUMNS} FROM responsibilities WHERE responsibility_id = ?1"
                ),
                [responsibility_id],
                responsibility_view_from_row,
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| {
                ContractError::NotFound(format!("responsibility {responsibility_id}"))
            })?;
        view.execution_wired = self.followup_wired(&view)?;
        Ok(view)
    }

    /// Lists responsibilities, newest-updated first. Deleted records are
    /// excluded unless `state` is explicitly `"deleted"`.
    pub fn list_responsibilities(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ResponsibilityView>, ContractError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let (sql, param): (String, String) = match state {
            Some(s) => (
                format!("SELECT {RESPONSIBILITY_COLUMNS} FROM responsibilities WHERE state = ?1 ORDER BY updated_at_ms DESC, responsibility_id ASC LIMIT ?2"),
                s.to_string(),
            ),
            None => (
                format!("SELECT {RESPONSIBILITY_COLUMNS} FROM responsibilities WHERE state <> 'deleted' ORDER BY updated_at_ms DESC, responsibility_id ASC LIMIT ?1"),
                String::new(),
            ),
        };
        let mut stmt = self.conn.prepare(&sql).map_err(storage)?;
        let mut rows = if state.is_some() {
            stmt.query_map(params![param, limit as i64], responsibility_view_from_row)
        } else {
            stmt.query_map([limit as i64], responsibility_view_from_row)
        }
        .map_err(storage)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(storage)?;
        for view in &mut rows { view.execution_wired = self.followup_wired(view)?; }
        Ok(rows)
    }

    /// Dry-run validation for a responsibility: no state change.
    pub fn validate_responsibility(
        &self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<ValidationReport, ContractError> {
        let view = self.get_responsibility(responsibility_id)?;
        let def = view.definition();
        let problems = validate_definition(&def);
        let checklist = fixture_checklist(&def);
        let next_run_ms = routine_next_run_ms(&def, now_ms).ok().flatten();
        Ok(ValidationReport {
            record_id: responsibility_id.to_string(),
            kind: "responsibility".to_string(),
            valid: problems.is_empty(),
            validation_errors: problems,
            checklist,
            next_run_ms,
        })
    }

    /// Explicit owner activation: `draft -> active` only, and only with a
    /// complete valid definition. Activation does NOT wire execution: the
    /// responsibility stays `execution_wired: false` and records no runs.
    pub fn activate_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<ResponsibilityView, ContractError> {
        self.ensure_storage_writable()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let view = self.get_responsibility(responsibility_id)?;
        if view.state != "draft" {
            return Err(invalid(format!(
                "responsibility {responsibility_id} cannot be activated from state '{}' (activate only from draft)",
                view.state
            )));
        }
        let problems = validate_definition(&view.definition());
        if !problems.is_empty() {
            return Err(invalid(format!(
                "responsibility {responsibility_id} definition is incomplete or ambiguous; fix it before activating: {}",
                problems.join("; ")
            )));
        }
        let next_run_ms = routine_next_run_ms(&view.definition(), now_ms)?;
        tx
            .execute(
                "UPDATE responsibilities SET state = 'active', next_run_ms = ?1, updated_at_ms = ?2 WHERE responsibility_id = ?3",
                params![next_run_ms, now_ms, responsibility_id],
            )
            .map_err(storage)?;
        let result = self.get_responsibility(responsibility_id)?;
        tx.commit().map_err(storage)?;
        Ok(result)
    }

    pub fn pause_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<ResponsibilityView, ContractError> {
        self.ensure_storage_writable()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let view = self.get_responsibility(responsibility_id)?;
        if view.state != "active" {
            return Err(invalid(format!(
                "responsibility {responsibility_id} cannot be paused from state '{}' (pause from active)",
                view.state
            )));
        }
        tx
            .execute(
                "UPDATE responsibilities SET state = 'paused', paused_from = 'active', updated_at_ms = ?1 WHERE responsibility_id = ?2",
                params![now_ms, responsibility_id],
            )
            .map_err(storage)?;
        let result = self.get_responsibility(responsibility_id)?;
        tx.commit().map_err(storage)?;
        Ok(result)
    }

    pub fn resume_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<ResponsibilityView, ContractError> {
        self.ensure_storage_writable()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let view = self.get_responsibility(responsibility_id)?;
        if view.state != "paused" {
            return Err(invalid(format!(
                "responsibility {responsibility_id} cannot be resumed from state '{}' (resume from paused)",
                view.state
            )));
        }
        let next_run_ms = routine_next_run_ms(&view.definition(), now_ms)?;
        tx
            .execute(
                "UPDATE responsibilities SET state = 'active', paused_from = NULL, next_run_ms = ?1, updated_at_ms = ?2 WHERE responsibility_id = ?3",
                params![next_run_ms, now_ms, responsibility_id],
            )
            .map_err(storage)?;
        let result = self.get_responsibility(responsibility_id)?;
        tx.commit().map_err(storage)?;
        Ok(result)
    }

    pub fn complete_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<ResponsibilityView, ContractError> {
        self.ensure_storage_writable()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let view = self.get_responsibility(responsibility_id)?;
        if view.state != "active" && view.state != "paused" {
            return Err(invalid(format!(
                "responsibility {responsibility_id} cannot be completed from state '{}' (complete from active or paused)",
                view.state
            )));
        }
        tx
            .execute(
                "UPDATE responsibilities SET state = 'completed', updated_at_ms = ?1 WHERE responsibility_id = ?2",
                params![now_ms, responsibility_id],
            )
            .map_err(storage)?;
        let result = self.get_responsibility(responsibility_id)?;
        tx.commit().map_err(storage)?;
        Ok(result)
    }

    pub fn disable_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<ResponsibilityView, ContractError> {
        self.ensure_storage_writable()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let view = self.get_responsibility(responsibility_id)?;
        if !matches!(
            view.state.as_str(),
            "draft" | "active" | "paused" | "completed"
        ) {
            return Err(invalid(format!(
                "responsibility {responsibility_id} cannot be disabled from state '{}'",
                view.state
            )));
        }
        tx
            .execute(
                "UPDATE responsibilities SET state = 'disabled', updated_at_ms = ?1 WHERE responsibility_id = ?2",
                params![now_ms, responsibility_id],
            )
            .map_err(storage)?;
        let result = self.get_responsibility(responsibility_id)?;
        tx.commit().map_err(storage)?;
        Ok(result)
    }

    /// Edit replaces the definition wholesale: the prior version is
    /// snapshotted and the record returns to `draft`.
    pub fn edit_responsibility(
        &mut self,
        responsibility_id: &str,
        def: &RoutineDefinition,
        expected_version: Option<i64>,
        now_ms: i64,
    ) -> Result<ResponsibilityView, ContractError> {
        self.ensure_storage_writable()?;
        // Read the live row on this connection while the write reservation is held.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let current = self.get_responsibility(responsibility_id)?;
        check_definition_version(expected_version, current.version)?;
        if !matches!(
            current.state.as_str(),
            "draft" | "active" | "paused" | "completed"
        ) {
            return Err(invalid(format!(
                "responsibility {responsibility_id} cannot be edited from state '{}'",
                current.state
            )));
        }
        let problems = validate_definition(def);
        if !problems.is_empty() {
            return Err(invalid(format!(
                "edited responsibility definition is incomplete or ambiguous and was not saved: {}",
                problems.join("; ")
            )));
        }
        let next_run_ms = routine_next_run_ms(def, now_ms)?;
        let snapshot = serde_json::to_string(&current)
            .map_err(|e| ContractError::Storage(format!("snapshot responsibility: {e}")))?;
        // A failed edit from older builds may have left a snapshot at the live version.
        tx
            .execute(
                "INSERT INTO responsibility_versions (responsibility_id, version, snapshot_json, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (responsibility_id, version) DO UPDATE SET
                     snapshot_json = excluded.snapshot_json, created_at_ms = excluded.created_at_ms",
                params![responsibility_id, current.version, snapshot, now_ms],
            )
            .map_err(storage)?;
        let (trigger_kind, schedule, timezone, event_source, event_name, event_filter) =
            trigger_columns(def);
        tx
            .execute(
                "UPDATE responsibilities SET title = ?1, objective = ?2, scope = ?3, owner = ?4,
                 trigger_kind = ?5, schedule = ?6, timezone = ?7, event_source = ?8,
                 event_name = ?9, event_filter = ?10, allowed_sources = ?11,
                 approval_boundary = ?12, expected_output = ?13, budget_json = ?14,
                 success_condition = ?15, stop_condition = ?16, stale_data_policy = ?17,
                 missed_execution_policy = ?18, requires_approval_for = ?19,
                 state = 'draft', paused_from = NULL, version = version + 1,
                 definition_complete = 1, validation_notes = '[]',
                 next_run_ms = ?20, updated_at_ms = ?21
                 WHERE responsibility_id = ?22",
                params![
                    def.title,
                    def.objective,
                    def.scope,
                    def.owner,
                    trigger_kind,
                    schedule,
                    timezone,
                    event_source,
                    event_name,
                    event_filter,
                    json(&def.allowed_sources),
                    def.approval_boundary,
                    def.expected_output,
                    json(&def.budget),
                    def.success_condition,
                    def.stop_condition,
                    def.stale_data_policy,
                    def.missed_execution_policy,
                    json(&def.requires_approval_for),
                    next_run_ms,
                    now_ms,
                    responsibility_id,
                ],
            )
            .map_err(storage)?;
        let edited = self.get_responsibility(responsibility_id)?;
        tx.commit().map_err(storage)?;
        Ok(edited)
    }

    pub fn list_responsibility_versions(
        &self,
        responsibility_id: &str,
    ) -> Result<Vec<ResponsibilityVersionView>, ContractError> {
        let current = self.get_responsibility(responsibility_id)?;
        let live_version = current.version;
        let mut out = vec![ResponsibilityVersionView {
            responsibility_id: responsibility_id.to_string(),
            version: current.version,
            snapshot: current.clone(),
            created_at_ms: current.updated_at_ms,
        }];
        let mut stmt = self
            .conn
            .prepare(
                "SELECT version, snapshot_json, created_at_ms FROM responsibility_versions
                 WHERE responsibility_id = ?1 AND version < ?2 ORDER BY version DESC",
            )
            .map_err(storage)?;
        let rows = stmt
            .query_map(params![responsibility_id, live_version], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        for (version, snapshot_json, created_at_ms) in rows {
            let snapshot: ResponsibilityView = serde_json::from_str(&snapshot_json)
                .map_err(|e| ContractError::Storage(format!("bad version snapshot: {e}")))?;
            out.push(ResponsibilityVersionView {
                responsibility_id: responsibility_id.to_string(),
                version,
                snapshot,
                created_at_ms,
            });
        }
        Ok(out)
    }

    /// Soft delete under the retention policy (same receipt shape as
    /// routines; responsibilities record no runs in this slice).
    pub fn delete_responsibility(
        &mut self,
        responsibility_id: &str,
        now_ms: i64,
    ) -> Result<DeletionReceipt, ContractError> {
        self.ensure_storage_writable()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let view = self.get_responsibility(responsibility_id)?;
        if view.state == "deleted" {
            return Err(invalid(format!(
                "responsibility {responsibility_id} is already deleted"
            )));
        }
        tx
            .execute(
                "UPDATE responsibilities SET state = 'deleted', updated_at_ms = ?1 WHERE responsibility_id = ?2",
                params![now_ms, responsibility_id],
            )
            .map_err(storage)?;
        let versions_retained: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM responsibility_versions WHERE responsibility_id = ?1 AND version < ?2",
                params![responsibility_id, view.version],
                |r| r.get::<_, i64>(0),
            )
            .map_err(storage)?
            + 1;
        let runs_retained = if self.current_schema_version()? >= 20 {
            tx.query_row("SELECT count(*) FROM responsibility_followup_runs WHERE responsibility_id=?1",
                [responsibility_id], |r| r.get::<_,i64>(0)).map_err(storage)?
        } else { 0 };
        tx.commit().map_err(storage)?;
        Ok(DeletionReceipt {
            record_id: responsibility_id.to_string(),
            kind: "responsibility".to_string(),
            deleted_at_ms: now_ms,
            versions_retained,
            runs_retained,
            note: "soft-deleted: record, prior versions and any follow-up receipts are retained for audit".to_string(),
        })
    }
}

// --- Unit tests (no inference; time is pinned) -----------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn complete_definition() -> RoutineDefinition {
        RoutineDefinition {
            title: "Weekday briefing".to_string(),
            objective: "Draft a weekday morning briefing from memory and inbox".to_string(),
            scope: "personal".to_string(),
            owner: "owner".to_string(),
            trigger: Some(RoutineTrigger::Schedule {
                schedule: "30 8 * * 1-5".to_string(),
                timezone: "America/Chicago".to_string(),
            }),
            allowed_sources: vec!["memory".to_string(), "inbox".to_string()],
            approval_boundary: Some(
                "read-only: draft only, never send; ask first for anything else".to_string(),
            ),
            expected_output: Some("a markdown briefing artifact".to_string()),
            budget: RoutineBudget::default(),
            success_condition: Some("briefing draft saved".to_string()),
            stop_condition: Some("stop after 3 consecutive source failures".to_string()),
            stale_data_policy: "fail".to_string(),
            missed_execution_policy: "report".to_string(),
            requires_approval_for: vec!["send".to_string()],
        }
    }

    #[test]
    fn definition_edits_leave_no_partial_history_and_recover_legacy_rows() {
        const NOW: i64 = 1_780_272_000_000; // 2026-06-01 UTC
        let tmp = tempfile::tempdir().expect("run with TMPDIR on local ext4");
        let db = tmp.path().join("routines.db");
        let mut store = DurableStore::open(&db).unwrap();
        let original = complete_definition();
        let routine_id = store.create_routine(&original, NOW).unwrap().routine_id;
        let responsibility_id = store
            .create_responsibility(&original, NOW)
            .unwrap()
            .responsibility_id;
        assert!(store.test_routine(&routine_id, NOW + 1).unwrap().passed);
        store.activate_routine(&routine_id, NOW + 2).unwrap();
        store
            .activate_responsibility(&responsibility_id, NOW + 2)
            .unwrap();

        let mut leap_day = original.clone();
        leap_day.trigger = Some(RoutineTrigger::Schedule {
            schedule: "0 9 29 2 *".into(),
            timezone: "Etc/UTC".into(),
        });
        assert!(validate_definition(&leap_day).is_empty());
        for error in [
            store
                .edit_routine(&routine_id, &leap_day, Some(1), NOW + 3)
                .unwrap_err(),
            store
                .edit_responsibility(&responsibility_id, &leap_day, Some(1), NOW + 3)
                .unwrap_err(),
        ] {
            assert!(matches!(
                error, ContractError::InvalidState(message) if message.contains("within 366 days")
            ));
        }

        // Fail the live update after the edit has attempted to write history.
        store
            .conn
            .execute_batch(
                "CREATE TEMP TRIGGER abort_routine_edit BEFORE UPDATE OF version ON routines
                 BEGIN SELECT RAISE(ABORT, 'fixture rejects routine update'); END;
                 CREATE TEMP TRIGGER abort_responsibility_edit BEFORE UPDATE OF version ON responsibilities
                 BEGIN SELECT RAISE(ABORT, 'fixture rejects responsibility update'); END;",
            )
            .unwrap();
        let mut edited = original.clone();
        edited.title = "Revised local briefing".into();
        edited.approval_boundary = Some("Draft in memory. Ask before any send.".into());
        assert!(matches!(
            store.edit_routine(&routine_id, &edited, Some(1), NOW + 4),
            Err(ContractError::Storage(message)) if message.contains("fixture rejects routine update")
        ));
        assert!(matches!(
            store.edit_responsibility(&responsibility_id, &edited, Some(1), NOW + 4),
            Err(ContractError::Storage(message)) if message.contains("fixture rejects responsibility update")
        ));

        drop(store);
        let mut store = DurableStore::open(&db).unwrap();
        for table in ["routine_versions", "responsibility_versions"] {
            let count: i64 = store
                .conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0))
                .unwrap();
            assert_eq!(count, 0, "a rejected edit left a row in {table}");
        }
        assert_eq!(store.get_routine(&routine_id).unwrap().state, "scheduled");
        assert_eq!(
            store.get_responsibility(&responsibility_id).unwrap().state,
            "active"
        );

        // Model the redundant version-1 snapshots left by the previous implementation.
        let routine = store.get_routine(&routine_id).unwrap();
        let responsibility = store.get_responsibility(&responsibility_id).unwrap();
        store
            .conn
            .execute(
                "INSERT INTO routine_versions VALUES (?1, 1, ?2, ?3)",
                params![routine_id, json(&routine), NOW + 3],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO responsibility_versions VALUES (?1, 1, ?2, ?3)",
                params![responsibility_id, json(&responsibility), NOW + 3],
            )
            .unwrap();
        assert_eq!(store.list_routine_versions(&routine_id).unwrap().len(), 1);
        assert_eq!(store.list_responsibility_versions(&responsibility_id).unwrap().len(), 1);

        store
            .edit_routine(&routine_id, &edited, Some(1), NOW + 5)
            .unwrap();
        store
            .edit_responsibility(&responsibility_id, &edited, Some(1), NOW + 5)
            .unwrap();
        drop(store);
        let mut store = DurableStore::open(&db).unwrap();
        let versions = store.list_routine_versions(&routine_id).unwrap();
        assert_eq!(versions.iter().map(|v| v.version).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(versions[0].snapshot.definition(), edited);
        assert_eq!(versions[0].snapshot.state, "draft");
        assert!(!versions[0].snapshot.fixture_test_passed);
        assert_eq!(versions[1].snapshot.definition(), original);
        assert_eq!(versions[1].snapshot.state, "scheduled");
        assert_eq!(versions[1].created_at_ms, NOW + 5);
        assert!(store.activate_routine(&routine_id, NOW + 6).is_err());
        assert!(store.run_routine_now(&routine_id, NOW + 6).is_err());
        assert_eq!(store.list_routine_runs(&routine_id, 10).unwrap().len(), 1);
        let versions = store.list_responsibility_versions(&responsibility_id).unwrap();
        assert_eq!(versions.iter().map(|v| v.version).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(versions[0].snapshot.definition(), edited);
        assert_eq!(versions[0].snapshot.state, "draft");
        assert!(!versions[0].snapshot.execution_wired);
        assert_eq!(versions[1].snapshot.definition(), original);
        assert_eq!(versions[1].snapshot.state, "active");
        assert_eq!(versions[1].created_at_ms, NOW + 5);
        assert!(store.list_notifications(10).unwrap().is_empty());
    }

    #[test]
    fn automate_draft_replays_across_connections_and_rolls_back_on_failure() {
        use std::sync::{Arc, Barrier};

        let tmp = tempfile::tempdir().expect("run with TMPDIR on local ext4");
        let db = tmp.path().join("automate.db");
        let mut store = DurableStore::open(&db).unwrap();
        store.create_thread("owner-thread", "personal", "Owner", "none", 1).unwrap();
        store.create_thread("work-thread", "work", "Work", "none", 1).unwrap();
        store.ensure_thread_send_tables().unwrap();
        store.conn.execute_batch(
            "CREATE TEMP TRIGGER reject_automate_receipt BEFORE INSERT ON automate_draft_sends
             BEGIN SELECT RAISE(ABORT, 'fixture rejects receipt'); END;",
        ).unwrap();
        assert!(matches!(
            store.send_automate_draft("owner-thread", "Draft briefing", "key", 2),
            Err(ContractError::Storage(msg)) if msg.contains("fixture rejects receipt")
        ));
        drop(store);

        let mut first = DurableStore::open(&db).unwrap();
        let mut second = DurableStore::open(&db).unwrap();
        let ready = Arc::new(Barrier::new(2));
        let other_ready = ready.clone();
        let other = std::thread::spawn(move || {
            other_ready.wait();
            second.send_automate_draft("owner-thread", "Draft briefing", "key", 3).unwrap()
        });
        ready.wait();
        let first_result = first.send_automate_draft("owner-thread", "Draft briefing", "key", 3).unwrap();
        let second_result = other.join().unwrap();
        assert_eq!(first_result.0, second_result.0);
        assert_eq!(first_result.1, second_result.1);
        assert_ne!(first_result.2, second_result.2);
        drop(first);

        let mut reopened = DurableStore::open(&db).unwrap();
        assert_eq!(
            reopened.send_automate_draft("owner-thread", "Draft briefing", "key", 4).unwrap(),
            (first_result.0.clone(), first_result.1.clone(), true)
        );
        assert!(matches!(
            reopened.send_automate_draft("owner-thread", "Draft briefing ", "key", 4),
            Err(ContractError::ConflictingRequestId { .. })
        ));
        let separate = reopened.send_automate_draft("work-thread", "Work briefing", "key", 4).unwrap();
        assert!(!separate.2);
        assert_ne!(first_result.1, separate.1);
        assert_eq!(reopened.get_routine(&separate.1).unwrap().scope, "work");
        let distinct = reopened.send_automate_draft("owner-thread", "Draft briefing", "other-key", 3).unwrap();
        assert!(!distinct.2);
        assert_ne!(first_result.1, distinct.1);
        for (table, expected) in [
            ("conversation_messages", 3), ("routines", 3), ("automate_draft_sends", 3),
            ("goals", 0), ("tasks", 0), ("routine_runs", 0), ("notifications", 0),
        ] {
            let count: i64 = reopened.conn.query_row(
                &format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)
            ).unwrap();
            assert_eq!(count, expected, "{table}");
        }

        // A recreated thread ID in another scope must never recover an old receipt.
        reopened.delete_thread("owner-thread").unwrap();
        reopened.create_thread("owner-thread", "different-scope", "New", "none", 5).unwrap();
        let recreated = reopened.send_automate_draft("owner-thread", "New briefing", "key", 6).unwrap();
        assert!(!recreated.2);
        assert_ne!(recreated.0.message_id, first_result.0.message_id);
        assert_ne!(recreated.1, first_result.1);
    }

    #[test]
    fn civil_from_unix_epoch_is_thursday() {
        let civil = civil_from_unix(0);
        assert_eq!((civil.year, civil.month, civil.day), (1970, 1, 1));
        assert_eq!(civil.weekday, 4);
        assert_eq!((civil.hour, civil.minute, civil.second), (0, 0, 0));
    }

    #[test]
    fn cron_parse_accepts_lists_ranges_steps_and_names() {
        let cron = parse_cron("0,30 9-17/2 * * mon-fri").unwrap();
        assert!(cron.matches(0, 9, 10, 12, 3));
        assert!(cron.matches(30, 17, 10, 12, 5));
        assert!(!cron.matches(15, 9, 10, 12, 3));
        assert!(!cron.matches(0, 10, 10, 12, 3));
        assert!(!cron.matches(0, 9, 10, 12, 6));
        let named = parse_cron("0 8 * jan mon").unwrap();
        assert!(named.matches(0, 8, 15, 1, 1));
        assert!(!named.matches(0, 8, 15, 2, 1));
        let step = parse_cron("*/15 * * * *").unwrap();
        assert!(step.matches(45, 3, 2, 2, 2));
        assert!(!step.matches(46, 3, 2, 2, 2));
        let sunday_seven = parse_cron("0 0 * * 7").unwrap();
        assert!(sunday_seven.matches(0, 0, 4, 1, 0));
    }

    #[test]
    fn cron_parse_rejects_bad_expressions() {
        for bad in [
            "0 9 * *",
            "61 9 * * *",
            "0 25 * * *",
            "0 9 32 * *",
            "0 9 * 13 *",
            "0 9 * * 8",
            "0 9 * * foo",
            "0 9 * * 5-2",
            "*/0 * * * *",
            "0 9 * * * extra",
        ] {
            assert!(parse_cron(bad).is_err(), "'{bad}' should not parse");
        }
    }

    #[test]
    fn cron_dom_dow_either_rule() {
        // Both restricted: the 1st of the month OR any Monday matches.
        let cron = parse_cron("0 9 1 * 1").unwrap();
        assert!(cron.matches(0, 9, 1, 3, 3));
        assert!(cron.matches(0, 9, 8, 3, 1));
        assert!(!cron.matches(0, 9, 8, 3, 3));
        // Only dom restricted: dow is ignored.
        let dom_only = parse_cron("0 9 15 * *").unwrap();
        assert!(dom_only.matches(0, 9, 15, 3, 0));
        assert!(!dom_only.matches(0, 9, 16, 3, 0));
    }

    #[test]
    fn tz_loads_chicago_offsets_and_rejects_unknown() {
        let tz = TzInfo::load("America/Chicago").unwrap();
        // 2026-12-10 12:00 UTC == 06:00 CST (UTC-6).
        assert_eq!(tz.offset_at(1_796_904_000), -6 * 3600);
        // 2026-07-01 12:00 UTC is CDT (UTC-5).
        assert_eq!(tz.offset_at(1_783_382_400), -5 * 3600);
        let civil = tz.utc_to_civil(1_796_904_000);
        assert_eq!((civil.hour, civil.minute), (6, 0));
        assert_eq!(civil.weekday, 4); // 2026-12-10 is a Thursday
        assert!(TzInfo::load("Mars/Olympus").is_err());
        assert!(TzInfo::load("../etc/passwd").is_err());
        assert!(TzInfo::load("/etc/passwd").is_err());
        assert!(TzInfo::load("").is_err());
        let utc = TzInfo::load("UTC").unwrap();
        assert_eq!(utc.offset_at(1_796_904_000), 0);
    }

    #[test]
    fn next_run_is_0830_chicago_same_day() {
        let tz = TzInfo::load("America/Chicago").unwrap();
        let cron = parse_cron("30 8 * * *").unwrap();
        // From 2026-12-10 12:00 UTC (06:00 CST): next 08:30 CST is 14:30 UTC.
        assert_eq!(
            next_run_after(&cron, &tz, 1_796_904_000_000),
            Some(1_796_913_000_000)
        );
        // From after 08:30 CST the same day: next run is tomorrow 08:30 CST.
        assert_eq!(
            next_run_after(&cron, &tz, 1_796_913_000_000),
            Some(1_796_913_000_000 + 86_400_000)
        );
    }

    #[test]
    fn next_run_skips_nonexistent_dst_time() {
        let tz = TzInfo::load("America/Chicago").unwrap();
        let cron = parse_cron("30 2 * * *").unwrap();
        // 2026-03-08 02:30 does not exist in Chicago (spring forward).
        // From 2026-03-08 06:00 UTC (00:00 CST) the next 02:30 is 2026-03-09
        // 02:30 CDT == 07:30 UTC.
        assert_eq!(
            next_run_after(&cron, &tz, 1_772_949_600_000),
            Some(1_773_041_400_000)
        );
    }

    #[test]
    fn next_run_returns_none_for_impossible_schedule() {
        let tz = TzInfo::load("UTC").unwrap();
        let cron = parse_cron("0 0 30 2 *").unwrap();
        assert_eq!(next_run_after(&cron, &tz, 1_796_904_000_000), None);
    }

    #[test]
    fn validate_definition_accepts_complete_definition() {
        assert!(validate_definition(&complete_definition()).is_empty());
    }

    #[test]
    fn validate_definition_flags_every_missing_point() {
        let mut def = complete_definition();
        def.objective = "   ".to_string();
        def.trigger = None;
        def.allowed_sources = vec![];
        def.approval_boundary = None;
        def.expected_output = None;
        def.success_condition = None;
        def.stop_condition = None;
        let problems = validate_definition(&def);
        assert!(problems.iter().any(|p| p.contains("objective")), "{problems:?}");
        assert!(problems.iter().any(|p| p.contains("trigger")), "{problems:?}");
        assert!(
            problems.iter().any(|p| p.contains("allowed_sources")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("approval_boundary")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("expected_output")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("success_condition")),
            "{problems:?}"
        );
        assert!(
            problems.iter().any(|p| p.contains("stop_condition")),
            "{problems:?}"
        );
    }

    #[test]
    fn validate_definition_rejects_bad_schedule_timezone_and_sources() {
        let mut def = complete_definition();
        def.trigger = Some(RoutineTrigger::Schedule {
            schedule: "61 9 * * *".to_string(),
            timezone: "America/Chicago".to_string(),
        });
        assert!(
            validate_definition(&def)
                .iter()
                .any(|p| p.contains("does not parse")),
            "{:?}",
            validate_definition(&def)
        );
        def.trigger = Some(RoutineTrigger::Schedule {
            schedule: "0 9 * * *".to_string(),
            timezone: "Mars/Olympus".to_string(),
        });
        assert!(
            validate_definition(&def)
                .iter()
                .any(|p| p.contains("unknown")),
            "{:?}",
            validate_definition(&def)
        );
        def.trigger = Some(RoutineTrigger::Schedule {
            schedule: "0 0 30 2 *".to_string(),
            timezone: "UTC".to_string(),
        });
        assert!(
            validate_definition(&def)
                .iter()
                .any(|p| p.contains("no upcoming run")),
            "{:?}",
            validate_definition(&def)
        );
        def.trigger = Some(RoutineTrigger::Schedule {
            schedule: "0 9 * * *".to_string(),
            timezone: "UTC".to_string(),
        });
        def.allowed_sources = vec!["telepathy".to_string()];
        assert!(
            validate_definition(&def)
                .iter()
                .any(|p| p.contains("unknown source")),
            "{:?}",
            validate_definition(&def)
        );
        def.allowed_sources = vec!["memory".to_string()];
        def.stale_data_policy = "yolo".to_string();
        assert!(
            validate_definition(&def)
                .iter()
                .any(|p| p.contains("stale_data_policy")),
            "{:?}",
            validate_definition(&def)
        );
    }

    #[test]
    fn validate_definition_accepts_feb_29_schedule() {
        let mut def = complete_definition();
        def.trigger = Some(RoutineTrigger::Schedule {
            schedule: "0 0 29 2 *".to_string(),
            timezone: "UTC".to_string(),
        });
        assert!(validate_definition(&def).is_empty(), "{:?}", validate_definition(&def));
    }

    #[test]
    fn fixture_checklist_fails_for_sources_outside_the_fixture() {
        let mut def = complete_definition();
        def.allowed_sources = vec!["memory".to_string(), "calendar".to_string()];
        let checklist = fixture_checklist(&def);
        let inputs = checklist
            .iter()
            .find(|item| item.name == "inputs_current")
            .unwrap();
        assert!(!inputs.passed);
        assert!(inputs.note.contains("calendar"));
        let clean = fixture_checklist(&complete_definition());
        assert!(clean.iter().all(|item| item.passed), "{clean:?}");
    }

    #[test]
    fn fixture_checklist_requires_an_approval_stop() {
        let mut def = complete_definition();
        def.requires_approval_for = vec![];
        def.approval_boundary = Some("do whatever is needed".to_string());
        let checklist = fixture_checklist(&def);
        let stop = checklist
            .iter()
            .find(|item| item.name == "stops_at_approval_point")
            .unwrap();
        assert!(!stop.passed);
    }
}
