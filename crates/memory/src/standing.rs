//! Owner-configured standing note schedules. An occurrence and its queued task commit together.
use cognitive_cognition::{StandingGoalStatus, StandingNoteEvent, StandingSchedule};
use cognitive_contracts::{sha256_hex, ContractError, SubmitGoalRequest};
use rusqlite::{params, OptionalExtension, TransactionBehavior};

use crate::DurableStore;

pub(crate) const REQUEST_PREFIX: &str = "standing-note:";
const MAX_NOTE_BYTES: usize = 16 * 1024;
const MAX_DISPATCH_PER_TICK: usize = 16;

impl DurableStore {
    pub fn register_standing_note(
        &mut self,
        schedule: &StandingSchedule,
        input: &[u8],
    ) -> Result<StandingGoalStatus, ContractError> {
        self.register_note_trigger(schedule, input, false)
    }

    pub fn register_note_trigger(
        &mut self,
        schedule: &StandingSchedule,
        input: &[u8],
        on_review_request: bool,
    ) -> Result<StandingGoalStatus, ContractError> {
        schedule.validate()?;
        if input.len() > MAX_NOTE_BYTES || std::str::from_utf8(input).map_or(true, |s| s.trim().is_empty()) {
            return Err(ContractError::InvalidState("standing note must be nonempty UTF-8, at most 16 KiB".into()));
        }
        let config = serde_json::to_string(schedule).map_err(serialization)?;
        let prefix = if on_review_request { "review" } else { "schedule" };
        let id = format!("{prefix}-{}", sha256_hex(format!("{config}:{}", sha256_hex(input)).as_bytes()));
        self.ensure_storage_writable()?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        tx.execute(
            "INSERT INTO standing_note_goals
             (standing_id, schedule_json, input_bytes, first_due_ms, expires_ms, max_runs)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(standing_id) DO NOTHING",
            params![id, config, input, schedule.first_due_ms, schedule.expires_ms, schedule.max_runs],
        ).map_err(storage)?;
        if on_review_request {
            tx.execute("INSERT OR IGNORE INTO standing_review_triggers(standing_id) VALUES (?1)", [&id])
                .map_err(storage)?;
        }
        tx.commit().map_err(storage)?;
        self.standing_note_status(&id)
    }

    pub fn standing_note_status(&self, id: &str) -> Result<StandingGoalStatus, ContractError> {
        let (config, stopped, runs, last_due_ms, last_goal_id, on_review_request, review_pending) = self.conn.query_row(
            "SELECT schedule_json, stopped, runs, last_due_ms, last_goal_id,
                    t.standing_id IS NOT NULL, t.first_pending_ms IS NOT NULL
             FROM standing_note_goals s LEFT JOIN standing_review_triggers t USING(standing_id)
             WHERE s.standing_id = ?1",
            [id],
            |row| Ok((row.get::<_, String>(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?)),
        ).optional().map_err(storage)?.ok_or_else(|| ContractError::NotFound(format!("standing goal {id}")))?;
        Ok(StandingGoalStatus {
            id: id.into(),
            schedule: serde_json::from_str(&config).map_err(serialization)?,
            on_review_request, review_pending, stopped, runs, last_due_ms, last_goal_id,
        })
    }

    pub fn stop_standing_note(&mut self, id: &str) -> Result<StandingGoalStatus, ContractError> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        tx.execute(
            "UPDATE standing_note_goals SET stopped = 1 WHERE standing_id = ?1", [id],
        ).map_err(storage)?;
        tx.execute("UPDATE standing_review_triggers SET first_pending_ms=NULL,last_pending_ms=NULL
            WHERE standing_id=?1", [id]).map_err(storage)?;
        tx.commit().map_err(storage)?;
        self.standing_note_status(id)
    }

    /// Returns true for a newly accepted event and false for an exact replay.
    pub fn observe_standing_note(&mut self, event: &StandingNoteEvent, now_ms: i64)
        -> Result<bool, ContractError>
    {
        let StandingNoteEvent::ReviewRequested { event_id, standing_id, correlation_id, observed_ms } = event;
        let valid_id = |id: &str| (1..=128).contains(&id.len())
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b));
        if !valid_id(event_id) || !valid_id(correlation_id) || !valid_id(standing_id)
            || !(0..=now_ms).contains(observed_ms) {
            return Err(ContractError::InvalidState("invalid event identifier or observation time".into()));
        }
        self.ensure_storage_writable()?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        let replay: Option<bool> = tx.query_row(
            "SELECT standing_id=?2 AND correlation_id=?3 AND observed_ms=?4
             FROM standing_review_events WHERE event_id=?1",
            params![event_id, standing_id, correlation_id, observed_ms], |r| r.get(0),
        ).optional().map_err(storage)?;
        if let Some(matches) = replay {
            return if matches { Ok(false) } else {
                Err(ContractError::InvalidState("conflicting reuse of event ID".into()))
            };
        }
        let accepted = tx.execute(
            "UPDATE standing_review_triggers SET first_pending_ms=COALESCE(first_pending_ms,?2),
                last_pending_ms=MAX(COALESCE(last_pending_ms,?2),?2)
             WHERE standing_id=?1 AND standing_id IN (
                SELECT standing_id FROM standing_note_goals WHERE stopped=0 AND runs<max_runs
                AND expires_ms>?2) AND (SELECT global_pause FROM system_control WHERE singleton_id=1)=0",
            params![standing_id, now_ms],
        ).map_err(storage)?;
        if accepted == 0 {
            return Err(ContractError::InvalidState("review trigger unavailable or paused".into()));
        }
        tx.execute("INSERT INTO standing_review_events
            (event_id,standing_id,correlation_id,observed_ms,received_ms) VALUES (?1,?2,?3,?4,?5)",
            params![event_id,standing_id,correlation_id,observed_ms,now_ms]).map_err(storage)?;
        tx.commit().map_err(storage)?;
        Ok(true)
    }

    pub fn tick_standing_notes(&mut self, now_ms: i64) -> Result<Vec<String>, ContractError> {
        self.ensure_storage_writable()?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        let paused: bool = tx.query_row(
            "SELECT global_pause <> 0 FROM system_control WHERE singleton_id = 1", [],
            |row| row.get(0),
        ).map_err(storage)?;
        if paused {
            return Ok(Vec::new());
        }

        let mut dispatched = Vec::new();
        {
            let mut select = tx.prepare(
                "SELECT s.standing_id, s.schedule_json, s.runs, s.last_due_ms
                 FROM standing_note_goals s
                 LEFT JOIN goals g ON s.last_goal_id = g.goal_id
                 LEFT JOIN standing_review_triggers t USING(standing_id)
                 WHERE s.stopped = 0 AND s.runs < s.max_runs
                   AND s.first_due_ms <= ?1 AND s.expires_ms > ?1
                   AND (t.standing_id IS NULL OR (
                     (t.last_pending_ms <= ?1-5000 OR t.first_pending_ms <= ?1-30000)
                     AND (t.dispatched_ms IS NULL OR
                       ?1-t.dispatched_ms >= json_extract(s.schedule_json,'$.interval_minutes')*60000)))
                   AND (g.status IS NULL OR g.status NOT IN ('active', 'suspended'))
                 ORDER BY COALESCE(s.last_due_ms, s.first_due_ms), s.standing_id",
            ).map_err(storage)?;
            let mut rows = select.query([now_ms]).map_err(storage)?;
            let mut due = Vec::new();
            while let Some(row) = rows.next().map_err(storage)? {
                let id: String = row.get(0).map_err(storage)?;
                let config: String = row.get(1).map_err(storage)?;
                let schedule: StandingSchedule = serde_json::from_str(&config).map_err(serialization)?;
                let runs = row.get(2).map_err(storage)?;
                let last_due = row.get(3).map_err(storage)?;
                if let Some(occurrence) = schedule.due_occurrence(now_ms, last_due, runs) {
                    due.push((id, occurrence));
                    if due.len() == MAX_DISPATCH_PER_TICK {
                        break;
                    }
                }
            }
            drop(rows);
            drop(select);
            for (id, occurrence) in due {
                let input = tx.query_row(
                    "SELECT input_bytes FROM standing_note_goals WHERE standing_id = ?1",
                    [&id], |row| row.get(0),
                ).map_err(storage)?;
                let request_id = format!("{REQUEST_PREFIX}{id}:{occurrence}");
                let digest = sha256_hex(request_id.as_bytes());
                let goal_id = format!("goal-standing-{digest}");
                let req = SubmitGoalRequest {
                    request_id,
                    owner: "owner".into(),
                    scope: "notes.local".into(),
                    goal_kind: "classify_note".into(),
                    input_ref: format!("standing:{id}"),
                    input_bytes: input,
                    priority: 50,
                };
                Self::insert_queued_goal(
                    &tx, &req, &goal_id, &format!("task-standing-{digest}"),
                    &format!("evt-standing-{digest}"), now_ms,
                )?;
                tx.execute(
                    "INSERT INTO goal_budgets (goal_id, max_steps, max_tokens, max_wall_ms, updated_at_ms)
                     SELECT ?1, max_steps, max_tokens, max_wall_ms, ?2
                     FROM standing_goal_budgets
                     WHERE standing_id = ?3",
                    params![goal_id, now_ms, id],
                )
                .map_err(storage)?;
                tx.execute(
                    "UPDATE standing_note_goals SET runs = runs + 1, last_due_ms = ?1, last_goal_id = ?2
                     WHERE standing_id = ?3",
                    params![occurrence, goal_id, id],
                ).map_err(storage)?;
                tx.execute("UPDATE standing_review_triggers SET first_pending_ms=NULL,
                    last_pending_ms=NULL, dispatched_ms=?2 WHERE standing_id=?1",
                    params![id, now_ms]).map_err(storage)?;
                dispatched.push(goal_id);
            }
        }
        tx.commit().map_err(storage)?;
        Ok(dispatched)
    }
}

fn storage(error: rusqlite::Error) -> ContractError {
    ContractError::Storage(error.to_string())
}

fn serialization(error: serde_json::Error) -> ContractError {
    ContractError::Serialization(error.to_string())
}
