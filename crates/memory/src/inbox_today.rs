//! §16.1 Offline Inbox & Commitment Capture and §16.2 Today View, DST Recurrence & Outage Catch-up.

use cognitive_contracts::ops::{
    CaptureInboxRequest, CatchupDigest, CommitmentRecord, ConfirmCommitmentRequest, InboxItem,
    RecurringReminderSpec, ReminderOccurrenceView, ReminderTickOutcome, TodayEntry, TodayView,
};
use cognitive_contracts::ContractError;
use rusqlite::{params, OptionalExtension};

use crate::DurableStore;

const MS_PER_MINUTE: i64 = 60_000;
const MS_PER_HOUR: i64 = 3_600_000;
const MS_PER_DAY: i64 = 86_400_000;

impl DurableStore {
    // --- §16.1 Offline Inbox & Commitment Capture ---

    /// Captures a note, URL reference, or extension snippet into SQLite while the workstation is
    /// offline and inference is disabled. Saving a URL stores an inert reference without fetching.
    pub fn capture_inbox_item(
        &mut self,
        req: &CaptureInboxRequest,
        now_ms: i64,
    ) -> Result<InboxItem, ContractError> {
        let req_sha = req.canonical_sha256();
        if let Some((existing_id, existing_sha)) = self
            .conn
            .query_row(
                "SELECT inbox_id, request_sha256 FROM inbox_items WHERE request_id = ?1",
                params![req.request_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
        {
            if existing_sha == req_sha {
                return self.get_inbox_item(&existing_id);
            }
            return Err(ContractError::ConflictingRequestId {
                request_id: req.request_id.clone(),
            });
        }

        self.ensure_storage_writable()?;

        let (proposed_title, proposed_local_date, date_ambiguous) =
            propose_deterministic_title_and_date(&req.raw_text, &req.owner_timezone, now_ms);

        let inbox_id = self.next_id("inb", now_ms, &req.request_id);
        self.conn
            .execute(
                "INSERT INTO inbox_items (
                    inbox_id, request_id, request_sha256, raw_text, source, scope,
                    url_ref, status, proposed_title, proposed_local_date, date_ambiguous,
                    linked_commitment_id, captured_at_ms, updated_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'open', ?8, ?9, ?10, NULL, ?11, ?11)",
                params![
                    inbox_id,
                    req.request_id,
                    req_sha,
                    req.raw_text,
                    req.source,
                    req.scope,
                    req.url_ref,
                    proposed_title,
                    proposed_local_date,
                    i32::from(date_ambiguous),
                    now_ms,
                ],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        self.get_inbox_item(&inbox_id)
    }

    pub fn get_inbox_item(&self, inbox_id: &str) -> Result<InboxItem, ContractError> {
        self.conn
            .query_row(
                "SELECT inbox_id, request_id, raw_text, source, scope, url_ref, status,
                        proposed_title, proposed_local_date, date_ambiguous,
                        linked_commitment_id, captured_at_ms
                 FROM inbox_items
                 WHERE inbox_id = ?1",
                params![inbox_id],
                |r| {
                    Ok(InboxItem {
                        inbox_id: r.get(0)?,
                        request_id: r.get(1)?,
                        raw_text: r.get(2)?,
                        source: r.get(3)?,
                        scope: r.get(4)?,
                        url_ref: r.get(5)?,
                        status: r.get(6)?,
                        proposed_title: r.get(7)?,
                        proposed_local_date: r.get(8)?,
                        date_ambiguous: r.get::<_, i32>(9)? != 0,
                        linked_commitment_id: r.get(10)?,
                        captured_at_ms: r.get(11)?,
                    })
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("inbox_item '{inbox_id}'")))
    }

    pub fn list_inbox_items(&self) -> Result<Vec<InboxItem>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT inbox_id, request_id, raw_text, source, scope, url_ref, status,
                        proposed_title, proposed_local_date, date_ambiguous,
                        linked_commitment_id, captured_at_ms
                 FROM inbox_items
                 ORDER BY captured_at_ms DESC",
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(InboxItem {
                    inbox_id: r.get(0)?,
                    request_id: r.get(1)?,
                    raw_text: r.get(2)?,
                    source: r.get(3)?,
                    scope: r.get(4)?,
                    url_ref: r.get(5)?,
                    status: r.get(6)?,
                    proposed_title: r.get(7)?,
                    proposed_local_date: r.get(8)?,
                    date_ambiguous: r.get::<_, i32>(9)? != 0,
                    linked_commitment_id: r.get(10)?,
                    captured_at_ms: r.get(11)?,
                })
            })
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(rows)
    }

    /// Atomically commits a confirmed commitment and links it to its originating Inbox item.
    /// Repeated clicks (matching `confirm_request_id` OR already-confirmed `inbox_id` with identical
    /// date/title) return the existing commitment idempotently (§16.1).
    pub fn confirm_inbox_commitment(
        &mut self,
        req: &ConfirmCommitmentRequest,
        now_ms: i64,
    ) -> Result<CommitmentRecord, ContractError> {
        let due_date = req
            .due_local_date
            .as_deref()
            .map(validate_due_local_date)
            .transpose()?;
        if let Some(existing_cid) = self
            .conn
            .query_row(
                "SELECT commitment_id FROM commitments WHERE confirm_request_id = ?1",
                params![req.confirm_request_id],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
        {
            return self.get_commitment(&existing_cid);
        }

        let inbox = self.get_inbox_item(&req.inbox_id)?;
        if let Some(linked_cid) = &inbox.linked_commitment_id {
            let existing = self.get_commitment(linked_cid)?;
            if existing.title == req.title && existing.due_local_date == req.due_local_date {
                return Ok(existing);
            }
            return Err(ContractError::ConflictingRequestId {
                request_id: req.confirm_request_id.clone(),
            });
        }

        self.ensure_storage_writable()?;

        let resolved_due_ms = match req.due_at_ms {
            Some(ms) => Some(ms),
            None => due_date
                .map(|date| resolve_due_local_date(date, &req.timezone))
                .transpose()?,
        };

        let commitment_id = self.next_id("cmt", now_ms, &req.confirm_request_id);
        let tx = self
            .conn
            .transaction()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "INSERT INTO commitments (
                commitment_id, confirm_request_id, origin_inbox_id, title,
                due_local_date, due_at_ms, is_all_day, timezone, scope,
                status, outcome_note, version, created_at_ms, completed_at_ms, updated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'upcoming', NULL, 1, ?10, NULL, ?10)",
            params![
                commitment_id,
                req.confirm_request_id,
                req.inbox_id,
                req.title,
                req.due_local_date,
                resolved_due_ms,
                i32::from(req.is_all_day),
                req.timezone,
                inbox.scope,
                now_ms,
            ],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.execute(
            "UPDATE inbox_items
             SET status = 'confirmed', linked_commitment_id = ?1, updated_at_ms = ?2
             WHERE inbox_id = ?3",
            params![commitment_id, now_ms, req.inbox_id],
        )
        .map_err(|e| ContractError::Storage(e.to_string()))?;

        tx.commit()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        self.get_commitment(&commitment_id)
    }

    /// Updates a commitment's title or due date while preserving the original Inbox capture text
    /// and provenance untouched (§16.1).
    pub fn edit_commitment(
        &mut self,
        commitment_id: &str,
        new_title: &str,
        new_due_local_date: Option<&str>,
        now_ms: i64,
    ) -> Result<CommitmentRecord, ContractError> {
        let current = self.get_commitment(commitment_id)?;
        let new_due_ms = new_due_local_date
            .map(|date| resolve_due_local_date(validate_due_local_date(date)?, &current.timezone))
            .transpose()?;

        self.conn
            .execute(
                "UPDATE commitments
                 SET title = ?1, due_local_date = ?2, due_at_ms = ?3,
                     version = version + 1, updated_at_ms = ?4
                 WHERE commitment_id = ?5",
                params![new_title, new_due_local_date, new_due_ms, now_ms, commitment_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        self.get_commitment(commitment_id)
    }

    /// Marks a commitment completed, removing it from upcoming work while keeping an inspectable
    /// outcome record (§16.1).
    pub fn complete_commitment(
        &mut self,
        commitment_id: &str,
        outcome_note: &str,
        now_ms: i64,
    ) -> Result<CommitmentRecord, ContractError> {
        let updated = self
            .conn
            .execute(
                "UPDATE commitments
                 SET status = 'completed',
                     outcome_note = ?1,
                     completed_at_ms = ?2,
                     version = version + 1,
                     updated_at_ms = ?2
                 WHERE commitment_id = ?3",
                params![outcome_note, now_ms, commitment_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        if updated == 0 {
            return Err(ContractError::NotFound(format!(
                "commitment '{commitment_id}'"
            )));
        }
        self.get_commitment(commitment_id)
    }

    /// Phase 2 slice A: durable commitment list (status filter +
    /// pagination). Due items first, undated last.
    pub fn list_commitments(
        &self,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<CommitmentRecord>, ContractError> {
        if let Some(s) = status {
            if !matches!(s, "upcoming" | "completed" | "cancelled") {
                return Err(ContractError::InvalidState(format!(
                    "unknown commitment status '{s}'"
                )));
            }
        }
        let limit = limit.clamp(1, 200);
        let offset = offset.max(0);
        let mut stmt = self
            .conn
            .prepare(
                "SELECT c.commitment_id, c.origin_inbox_id, i.raw_text, c.title,
                        c.due_local_date, c.due_at_ms, c.is_all_day, c.timezone,
                        c.scope, c.status, c.outcome_note, c.version,
                        c.created_at_ms, c.completed_at_ms
                 FROM commitments c
                 JOIN inbox_items i ON i.inbox_id = c.origin_inbox_id
                 WHERE (?1 IS NULL OR c.status = ?1)
                 ORDER BY (c.due_at_ms IS NULL), c.due_at_ms ASC, c.created_at_ms DESC
                 LIMIT ?2 OFFSET ?3",
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map(params![status, limit, offset], |r| {
                Ok(CommitmentRecord {
                    commitment_id: r.get(0)?,
                    origin_inbox_id: r.get(1)?,
                    origin_raw_text: r.get(2)?,
                    title: r.get(3)?,
                    due_local_date: r.get(4)?,
                    due_at_ms: r.get(5)?,
                    is_all_day: r.get::<_, i32>(6)? != 0,
                    timezone: r.get(7)?,
                    scope: r.get(8)?,
                    status: r.get(9)?,
                    outcome_note: r.get(10)?,
                    version: r.get(11)?,
                    created_at_ms: r.get(12)?,
                    completed_at_ms: r.get(13)?,
                })
            })
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(rows)
    }

    /// Phase 2 slice A: snoozes an upcoming commitment by a duration.
    /// The new deadline is computed from server time only (SEC-P2-01):
    /// the caller supplies a duration (1 ms .. 30 days), never a clock
    /// reading. The local due date is recomputed from the new instant in
    /// the commitment's own timezone so date and instant stay consistent.
    /// Completed/cancelled commitments cannot be snoozed.
    pub fn snooze_commitment(
        &mut self,
        commitment_id: &str,
        snooze_ms: i64,
        now_ms: i64,
    ) -> Result<CommitmentRecord, ContractError> {
        const MAX_SNOOZE_MS: i64 = 30 * MS_PER_DAY;
        if snooze_ms <= 0 || snooze_ms > MAX_SNOOZE_MS {
            return Err(ContractError::InvalidState(format!(
                "snooze_ms must be between 1 and {MAX_SNOOZE_MS}"
            )));
        }
        let current = self.get_commitment(commitment_id)?;
        if current.status != "upcoming" {
            return Err(ContractError::InvalidState(format!(
                "commitment '{commitment_id}' is {} and cannot be snoozed",
                current.status
            )));
        }
        let new_due_ms = now_ms + snooze_ms;
        let (y, m, d, _) = utc_ms_to_local_date_and_weekday(new_due_ms, &current.timezone);
        let new_date = format!("{y:04}-{m:02}-{d:02}");
        self.conn
            .execute(
                "UPDATE commitments
                 SET due_at_ms = ?1, due_local_date = ?2,
                     version = version + 1, updated_at_ms = ?3
                 WHERE commitment_id = ?4",
                params![new_due_ms, new_date, now_ms, commitment_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        self.get_commitment(commitment_id)
    }

    /// Phase 2 slice A: reschedules an upcoming commitment. Either a new
    /// local date (resolved to 09:00 local, as `edit_commitment` does) or
    /// an explicit instant (which must be in the future per server time,
    /// SEC-P2-01) is required; when both are given the instant wins and
    /// the date is recomputed from it. Completed/cancelled commitments
    /// cannot be rescheduled.
    pub fn reschedule_commitment(
        &mut self,
        commitment_id: &str,
        due_local_date: Option<&str>,
        due_at_ms: Option<i64>,
        now_ms: i64,
    ) -> Result<CommitmentRecord, ContractError> {
        let current = self.get_commitment(commitment_id)?;
        if current.status != "upcoming" {
            return Err(ContractError::InvalidState(format!(
                "commitment '{commitment_id}' is {} and cannot be rescheduled",
                current.status
            )));
        }
        if due_local_date.is_none() && due_at_ms.is_none() {
            return Err(ContractError::InvalidState(
                "reschedule requires due_local_date or due_at_ms".into(),
            ));
        }
        let due_date = due_local_date.map(validate_due_local_date).transpose()?;
        if let Some(ms) = due_at_ms {
            if ms <= now_ms {
                return Err(ContractError::InvalidState(
                    "due_at_ms must be in the future".into(),
                ));
            }
        }
        let (new_date, new_ms) = match (due_at_ms, due_date) {
            (Some(ms), _) => {
                let (y, m, d, _) = utc_ms_to_local_date_and_weekday(ms, &current.timezone);
                (format!("{y:04}-{m:02}-{d:02}"), Some(ms))
            }
            (None, Some((y, m, d))) => {
                let ms = resolve_due_local_date((y, m, d), &current.timezone)?;
                (format!("{y:04}-{m:02}-{d:02}"), Some(ms))
            }
            (None, None) => unreachable!("guarded above"),
        };
        self.conn
            .execute(
                "UPDATE commitments
                 SET due_local_date = ?1, due_at_ms = ?2,
                     version = version + 1, updated_at_ms = ?3
                 WHERE commitment_id = ?4",
                params![new_date, new_ms, now_ms, commitment_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        self.get_commitment(commitment_id)
    }

    /// Phase 2 slice A: cancels an upcoming commitment. This is the only
    /// transition that reaches the `cancelled` status. Cancelling an
    /// already-cancelled commitment is a safe no-op returning the record;
    /// a completed commitment cannot be cancelled.
    pub fn cancel_commitment(
        &mut self,
        commitment_id: &str,
        now_ms: i64,
    ) -> Result<CommitmentRecord, ContractError> {
        let current = self.get_commitment(commitment_id)?;
        match current.status.as_str() {
            "cancelled" => return Ok(current),
            "upcoming" => {}
            other => {
                return Err(ContractError::InvalidState(format!(
                    "commitment '{commitment_id}' is {other} and cannot be cancelled"
                )));
            }
        }
        self.conn
            .execute(
                "UPDATE commitments
                 SET status = 'cancelled', version = version + 1, updated_at_ms = ?1
                 WHERE commitment_id = ?2",
                params![now_ms, commitment_id],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        self.get_commitment(commitment_id)
    }

    pub fn get_commitment(&self, commitment_id: &str) -> Result<CommitmentRecord, ContractError> {
        self.conn
            .query_row(
                "SELECT c.commitment_id, c.origin_inbox_id, i.raw_text, c.title,
                        c.due_local_date, c.due_at_ms, c.is_all_day, c.timezone,
                        c.scope, c.status, c.outcome_note, c.version,
                        c.created_at_ms, c.completed_at_ms
                 FROM commitments c
                 JOIN inbox_items i ON i.inbox_id = c.origin_inbox_id
                 WHERE c.commitment_id = ?1",
                params![commitment_id],
                |r| {
                    Ok(CommitmentRecord {
                        commitment_id: r.get(0)?,
                        origin_inbox_id: r.get(1)?,
                        origin_raw_text: r.get(2)?,
                        title: r.get(3)?,
                        due_local_date: r.get(4)?,
                        due_at_ms: r.get(5)?,
                        is_all_day: r.get::<_, i32>(6)? != 0,
                        timezone: r.get(7)?,
                        scope: r.get(8)?,
                        status: r.get(9)?,
                        outcome_note: r.get(10)?,
                        version: r.get(11)?,
                        created_at_ms: r.get(12)?,
                        completed_at_ms: r.get(13)?,
                    })
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("commitment '{commitment_id}'")))
    }

    // --- §16.2 Recurring Reminders, DST / Outage Handling & Today View ---

    pub fn create_recurring_reminder(
        &mut self,
        spec: &RecurringReminderSpec,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.conn
            .execute(
                "INSERT INTO recurring_reminders (
                    reminder_id, title, scope, timezone, local_hour, local_minute,
                    skipped_hour_policy, repeated_hour_policy, catchup_policy,
                    quiet_start_hour, quiet_end_hour, active, created_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 1, ?12)",
                params![
                    spec.reminder_id,
                    spec.title,
                    spec.scope,
                    spec.timezone,
                    i64::from(spec.local_hour),
                    i64::from(spec.local_minute),
                    spec.skipped_hour_policy,
                    spec.repeated_hour_policy,
                    spec.catchup_policy,
                    spec.quiet_start_hour.map(i64::from),
                    spec.quiet_end_hour.map(i64::from),
                    now_ms,
                ],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(())
    }

    /// Evaluates active recurring reminders across `[window_start_ms, now_ms]`.
    /// - Generates stable `occurrence_key` (`<reminder_id>:YYYY-MM-DD`) so restarts and repeated
    ///   DST hours never duplicate deliveries.
    /// - Applies `skipped_hour_policy` and `repeated_hour_policy` deterministically.
    /// - Respects `snoozed_until_ms` without mutating `scheduled_due_ms`.
    /// - Delays routine delivery during `quiet_hours` while leaving due rows visible in `TodayView`.
    /// - Bundles `>= 2` overdue undelivered occurrences from downtime into a single catch-up digest
    ///   when `catchup_policy == "single_digest"`.
    pub fn evaluate_reminders(
        &mut self,
        window_start_ms: i64,
        now_ms: i64,
    ) -> Result<ReminderTickOutcome, ContractError> {
        let reminders: Vec<RecurringReminderSpec> = {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT reminder_id, title, scope, timezone, local_hour, local_minute,
                            skipped_hour_policy, repeated_hour_policy, catchup_policy,
                            quiet_start_hour, quiet_end_hour
                     FROM recurring_reminders
                     WHERE active = 1",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(RecurringReminderSpec {
                        reminder_id: r.get(0)?,
                        title: r.get(1)?,
                        scope: r.get(2)?,
                        timezone: r.get(3)?,
                        local_hour: r.get::<_, i64>(4)? as u8,
                        local_minute: r.get::<_, i64>(5)? as u8,
                        skipped_hour_policy: r.get(6)?,
                        repeated_hour_policy: r.get(7)?,
                        catchup_policy: r.get(8)?,
                        quiet_start_hour: r.get::<_, Option<i64>>(9)?.map(|v| v as u8),
                        quiet_end_hour: r.get::<_, Option<i64>>(10)?.map(|v| v as u8),
                    })
                })
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| ContractError::Storage(e.to_string()))?
        };

        // Materialize eligible daily occurrences in `[window_start_ms - 1 day, now_ms + 1 day]`
        for rem in &reminders {
            let start_day = (window_start_ms - MS_PER_DAY).div_euclid(MS_PER_DAY);
            let end_day = (now_ms + MS_PER_DAY).div_euclid(MS_PER_DAY);
            for day_idx in start_day..=end_day {
                let (y, m, d) = civil_from_days(day_idx);
                let Some(due_ms) = local_wall_to_utc_ms(
                    y,
                    m,
                    d,
                    rem.local_hour,
                    rem.local_minute,
                    &rem.timezone,
                    &rem.skipped_hour_policy,
                    &rem.repeated_hour_policy,
                ) else {
                    // `skipped_hour_policy == "skip"` on a spring-forward non-existent hour
                    continue;
                };
                if due_ms < window_start_ms || due_ms > now_ms {
                    continue;
                }
                let local_date = format!("{y:04}-{m:02}-{d:02}");
                let occ_key = format!("{}:{local_date}", rem.reminder_id);
                self.conn
                    .execute(
                        "INSERT OR IGNORE INTO reminder_occurrences (
                            occurrence_key, reminder_id, local_date, scheduled_due_ms,
                            snoozed_until_ms, delivery_state, delivered_at_ms, completion_state
                         ) VALUES (?1, ?2, ?3, ?4, NULL, 'pending', NULL, 'open')",
                        params![occ_key, rem.reminder_id, local_date, due_ms],
                    )
                    .map_err(|e| ContractError::Storage(e.to_string()))?;
            }
        }

        // Evaluate pending / quiet_deferred occurrences whose effective notify time <= now_ms
        let due_rows: Vec<(String, String, String, String, Option<u8>, Option<u8>, i64, Option<i64>)> = {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT o.occurrence_key, r.title, r.timezone, r.catchup_policy,
                            r.quiet_start_hour, r.quiet_end_hour,
                            o.scheduled_due_ms, o.snoozed_until_ms
                     FROM reminder_occurrences o
                     JOIN recurring_reminders r ON r.reminder_id = o.reminder_id
                     WHERE o.delivery_state IN ('pending', 'quiet_deferred')
                       AND COALESCE(o.snoozed_until_ms, o.scheduled_due_ms) <= ?1
                     ORDER BY o.scheduled_due_ms ASC",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![now_ms], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get::<_, Option<i64>>(4)?.map(|v| v as u8),
                        r.get::<_, Option<i64>>(5)?.map(|v| v as u8),
                        r.get(6)?,
                        r.get(7)?,
                    ))
                })
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| ContractError::Storage(e.to_string()))?
        };

        let mut delivered = Vec::new();
        let mut quiet_deferred = Vec::new();
        let mut digest_candidates: Vec<(String, String)> = Vec::new();

        for (occ_key, title, tz, catchup_policy, q_start, q_end, sched_ms, _snooze_ms) in due_rows {
            let cur_local_hour = utc_ms_to_local_hour(now_ms, &tz);
            if in_quiet_hours(cur_local_hour, q_start, q_end) {
                self.conn
                    .execute(
                        "UPDATE reminder_occurrences SET delivery_state = 'quiet_deferred' WHERE occurrence_key = ?1",
                        params![occ_key],
                    )
                    .map_err(|e| ContractError::Storage(e.to_string()))?;
                quiet_deferred.push(occ_key);
                continue;
            }

            // Overdue by > 12 hours counts toward downtime catch-up digest when >=2 accumulate
            if catchup_policy == "single_digest" && now_ms.saturating_sub(sched_ms) > 12 * MS_PER_HOUR {
                digest_candidates.push((occ_key, title));
            } else {
                self.conn
                    .execute(
                        "UPDATE reminder_occurrences
                         SET delivery_state = 'delivered', delivered_at_ms = ?1
                         WHERE occurrence_key = ?2",
                        params![now_ms, occ_key],
                    )
                    .map_err(|e| ContractError::Storage(e.to_string()))?;
                delivered.push(occ_key);
            }
        }

        let catchup_digest = if digest_candidates.len() >= 2 {
            let batch_id = self.next_id("digest", now_ms, &digest_candidates[0].0);
            let mut keys = Vec::new();
            for (occ_key, _) in &digest_candidates {
                self.conn
                    .execute(
                        "UPDATE reminder_occurrences
                         SET delivery_state = 'catchup_digested',
                             delivered_at_ms = ?1,
                             digest_batch_id = ?2
                         WHERE occurrence_key = ?3",
                        params![now_ms, batch_id, occ_key],
                    )
                    .map_err(|e| ContractError::Storage(e.to_string()))?;
                keys.push(occ_key.clone());
            }
            let summary = format!(
                "Catch-up digest ({} missed occurrences): {}",
                keys.len(),
                keys.join(", ")
            );
            Some(CatchupDigest {
                digest_batch_id: batch_id,
                occurrence_keys: keys,
                summary,
            })
        } else {
            for (occ_key, _) in digest_candidates {
                self.conn
                    .execute(
                        "UPDATE reminder_occurrences
                         SET delivery_state = 'delivered', delivered_at_ms = ?1
                         WHERE occurrence_key = ?2",
                        params![now_ms, occ_key],
                    )
                    .map_err(|e| ContractError::Storage(e.to_string()))?;
                delivered.push(occ_key);
            }
            None
        };

        Ok(ReminderTickOutcome {
            delivered_occurrences: delivered,
            quiet_deferred_occurrences: quiet_deferred,
            catchup_digest,
        })
    }

    /// Snoozes a single occurrence's notification delivery time while preserving `scheduled_due_ms`
    /// and leaving future recurrences untouched (§16.2).
    pub fn snooze_reminder_occurrence(
        &mut self,
        occurrence_key: &str,
        snoozed_until_ms: i64,
    ) -> Result<ReminderOccurrenceView, ContractError> {
        let updated = self
            .conn
            .execute(
                "UPDATE reminder_occurrences
                 SET snoozed_until_ms = ?1,
                     delivery_state = 'pending',
                     delivered_at_ms = NULL
                 WHERE occurrence_key = ?2",
                params![snoozed_until_ms, occurrence_key],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        if updated == 0 {
            return Err(ContractError::NotFound(format!(
                "reminder_occurrence '{occurrence_key}'"
            )));
        }
        self.get_reminder_occurrence(occurrence_key)
    }

    pub fn get_reminder_occurrence(
        &self,
        occurrence_key: &str,
    ) -> Result<ReminderOccurrenceView, ContractError> {
        self.conn
            .query_row(
                "SELECT o.occurrence_key, o.reminder_id, r.title, o.local_date,
                        o.scheduled_due_ms, o.snoozed_until_ms, o.delivery_state, o.completion_state
                 FROM reminder_occurrences o
                 JOIN recurring_reminders r ON r.reminder_id = o.reminder_id
                 WHERE o.occurrence_key = ?1",
                params![occurrence_key],
                |r| {
                    Ok(ReminderOccurrenceView {
                        occurrence_key: r.get(0)?,
                        reminder_id: r.get(1)?,
                        title: r.get(2)?,
                        local_date: r.get(3)?,
                        scheduled_due_ms: r.get(4)?,
                        snoozed_until_ms: r.get(5)?,
                        delivery_state: r.get(6)?,
                        completion_state: r.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?
            .ok_or_else(|| ContractError::NotFound(format!("occurrence '{occurrence_key}'")))
    }

    /// Assembles the §16.2 Today View (due commitments, open reminder occurrences including
    /// quiet-hours deferred items, drafts awaiting review, and tasks requiring an owner decision),
    /// sorted by due time with undated items separated, plus a template-based daily briefing.
    pub fn build_today_view(
        &self,
        owner_timezone: &str,
        now_ms: i64,
    ) -> Result<TodayView, ContractError> {
        let (y, m, d, _) = utc_ms_to_local_date_and_weekday(now_ms, owner_timezone);
        let owner_local_date = format!("{y:04}-{m:02}-{d:02}");

        let mut scheduled_items = Vec::new();
        let mut undated_items = Vec::new();

        // 1. Upcoming commitments
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT commitment_id, title, due_local_date, due_at_ms, updated_at_ms, origin_inbox_id
                     FROM commitments
                     WHERE status = 'upcoming'",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<i64>>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, String>(5)?,
                    ))
                })
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            for row in rows {
                let (cid, title, due_date, due_ms, updated_ms, origin_inbox_id) =
                    row.map_err(|e| ContractError::Storage(e.to_string()))?;
                let entry = TodayEntry {
                    item_id: cid,
                    item_kind: "commitment".to_string(),
                    title,
                    due_sort_ms: due_ms,
                    due_display: due_date.clone(),
                    reason_shown: match &due_date {
                        Some(dt) if dt.as_str() <= owner_local_date.as_str() => {
                            format!("commitment due on or before {owner_local_date}")
                        }
                        Some(dt) => format!("upcoming confirmed commitment ({dt})"),
                        None => "active commitment without deadline".to_string(),
                    },
                    next_action: "complete_commitment".to_string(),
                    source_refreshed_at_ms: updated_ms,
                    origin_inbox_id: Some(origin_inbox_id),
                };
                if entry.due_sort_ms.is_some() {
                    scheduled_items.push(entry);
                } else {
                    undated_items.push(entry);
                }
            }
        }

        // 2. Open recurring reminder occurrences (visible even during quiet hours!)
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT o.occurrence_key, r.title, o.local_date, o.scheduled_due_ms, o.delivery_state
                     FROM reminder_occurrences o
                     JOIN recurring_reminders r ON r.reminder_id = o.reminder_id
                     WHERE o.completion_state = 'open'
                       AND o.scheduled_due_ms <= ?1",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![now_ms + MS_PER_DAY], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                })
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            for row in rows {
                let (okey, title, ldate, due_ms, deliv) =
                    row.map_err(|e| ContractError::Storage(e.to_string()))?;
                scheduled_items.push(TodayEntry {
                    item_id: okey,
                    item_kind: "reminder".to_string(),
                    title,
                    due_sort_ms: Some(due_ms),
                    due_display: Some(ldate),
                    reason_shown: format!("scheduled reminder (delivery_state={deliv})"),
                    next_action: "acknowledge_or_snooze".to_string(),
                    source_refreshed_at_ms: now_ms,
                    origin_inbox_id: None,
                });
            }
        }

        // 3. Tasks needing owner review/decision (`blocked`, `unknown_outcome`, `awaiting_approval`)
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT task_id, task_kind, status, status_reason, updated_at_ms
                     FROM tasks
                     WHERE status IN ('awaiting_approval', 'blocked', 'unknown_outcome')
                       AND review_dismissed_at_ms IS NULL",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                })
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            for row in rows {
                let (tid, tkind, st, reason, updated_ms) =
                    row.map_err(|e| ContractError::Storage(e.to_string()))?;
                undated_items.push(TodayEntry {
                    item_id: tid,
                    item_kind: "task_decision".to_string(),
                    title: format!("Task {tkind} ({st})"),
                    due_sort_ms: None,
                    due_display: None,
                    reason_shown: reason.unwrap_or_else(|| format!("task in {st}")),
                    next_action: "open_needs_review".to_string(),
                    source_refreshed_at_ms: updated_ms,
                    origin_inbox_id: None,
                });
            }
        }

        if self.current_schema_version()? >= 19 {
            let mut stmt = self.conn.prepare(
                "SELECT u.run_id,r.title,u.due_ms,u.outcome_note,u.created_at_ms
                 FROM routine_runs u JOIN routines r USING(routine_id)
                 WHERE u.state='queued' AND u.due_ms IS NOT NULL
                 ORDER BY u.due_ms,u.run_id LIMIT 100"
            ).map_err(|e| ContractError::Storage(e.to_string()))?;
            let entries = stmt.query_map([], |row| Ok(TodayEntry {
                item_id: row.get(0)?,
                item_kind: "routine_run".into(),
                title: row.get(1)?,
                due_sort_ms: row.get(2)?,
                due_display: None,
                reason_shown: row.get(3)?,
                next_action: "view_routine_runs".into(),
                source_refreshed_at_ms: row.get(4)?,
                origin_inbox_id: None,
            })).map_err(|e| ContractError::Storage(e.to_string()))?;
            for entry in entries {
                scheduled_items.push(entry.map_err(|e| ContractError::Storage(e.to_string()))?);
            }
        }

        scheduled_items.sort_by_key(|e| (e.due_sort_ms.unwrap_or(i64::MAX), e.item_id.clone()));
        undated_items.sort_by_key(|e| e.item_id.clone());

        let briefing = format!(
            "Daily Briefing for {owner_local_date}: {} scheduled item(s), {} undated item(s) needing attention.",
            scheduled_items.len(),
            undated_items.len()
        );

        Ok(TodayView {
            generated_at_ms: now_ms,
            owner_local_date,
            scheduled_items,
            undated_items,
            daily_briefing_text: briefing,
        })
    }
}

// --- Pure Rust Civil Calendar & US IANA Timezone / DST Helpers ---

pub(crate) fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(y) - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u32;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + i64::from(doe) - 719_468
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = i64::from(yoe) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y as i32, m, d)
}

/// Weekday `0 = Sunday .. 6 = Saturday`.
fn weekday_from_days(days: i64) -> u32 {
    (days + 4).rem_euclid(7) as u32
}

fn nth_sunday_of_month(year: i32, month: u32, nth: u32) -> u32 {
    let first_days = days_from_civil(year, month, 1);
    let first_wd = weekday_from_days(first_days);
    let first_sunday = 1 + (7 - first_wd) % 7;
    first_sunday + (nth - 1) * 7
}

#[derive(Clone, Copy)]
struct ZoneRule {
    std_offset_minutes: i64,
    us_dst: bool,
}

fn parse_zone_rule(tz: &str) -> ZoneRule {
    match tz {
        "America/Chicago" => ZoneRule {
            std_offset_minutes: -360,
            us_dst: true,
        },
        "America/New_York" => ZoneRule {
            std_offset_minutes: -300,
            us_dst: true,
        },
        "America/Denver" => ZoneRule {
            std_offset_minutes: -420,
            us_dst: true,
        },
        "America/Los_Angeles" => ZoneRule {
            std_offset_minutes: -480,
            us_dst: true,
        },
        _ => ZoneRule {
            std_offset_minutes: 0,
            us_dst: false,
        },
    }
}

fn utc_offset_minutes_at(utc_ms: i64, rule: ZoneRule) -> i64 {
    if !rule.us_dst {
        return rule.std_offset_minutes;
    }
    let approx_year = civil_from_days(utc_ms.div_euclid(MS_PER_DAY)).0;
    let spring_day = nth_sunday_of_month(approx_year, 3, 2);
    // 02:00 local standard time -> UTC
    let dst_start_utc = days_from_civil(approx_year, 3, spring_day) * MS_PER_DAY
        + 2 * MS_PER_HOUR
        - rule.std_offset_minutes * MS_PER_MINUTE;

    let fall_day = nth_sunday_of_month(approx_year, 11, 1);
    // 02:00 local DST time (std + 60m) -> UTC
    let dst_end_utc = days_from_civil(approx_year, 11, fall_day) * MS_PER_DAY
        + 2 * MS_PER_HOUR
        - (rule.std_offset_minutes + 60) * MS_PER_MINUTE;

    if utc_ms >= dst_start_utc && utc_ms < dst_end_utc {
        rule.std_offset_minutes + 60
    } else {
        rule.std_offset_minutes
    }
}

fn utc_ms_to_local_date_and_weekday(utc_ms: i64, tz: &str) -> (i32, u32, u32, u32) {
    let rule = parse_zone_rule(tz);
    let offset_min = utc_offset_minutes_at(utc_ms, rule);
    let local_ms = utc_ms + offset_min * MS_PER_MINUTE;
    let local_days = local_ms.div_euclid(MS_PER_DAY);
    let (y, m, d) = civil_from_days(local_days);
    (y, m, d, weekday_from_days(local_days))
}

fn utc_ms_to_local_hour(utc_ms: i64, tz: &str) -> u8 {
    let rule = parse_zone_rule(tz);
    let offset_min = utc_offset_minutes_at(utc_ms, rule);
    let local_ms = utc_ms + offset_min * MS_PER_MINUTE;
    let ms_of_day = local_ms.rem_euclid(MS_PER_DAY);
    (ms_of_day / MS_PER_HOUR) as u8
}

/// Converts local `(y, m, d, hour, minute)` into UTC epoch ms, explicitly applying
/// `skipped_hour_policy` (`shift_forward` | `skip`) and `repeated_hour_policy`
/// (`first_occurrence` | `second_occurrence`) on US DST transition Sundays (§16.2).
pub fn local_wall_to_utc_ms(
    y: i32,
    m: u32,
    d: u32,
    hour: u8,
    minute: u8,
    tz: &str,
    skipped_policy: &str,
    repeated_policy: &str,
) -> Option<i64> {
    let rule = parse_zone_rule(tz);
    let base_day_ms = days_from_civil(y, m, d) * MS_PER_DAY;
    let wall_ms =
        base_day_ms + i64::from(hour) * MS_PER_HOUR + i64::from(minute) * MS_PER_MINUTE;

    if rule.us_dst {
        let spring_sunday = nth_sunday_of_month(y, 3, 2);
        if m == 3 && d == spring_sunday && hour == 2 {
            // 02:00..02:59 does not exist on spring-forward Sunday
            if skipped_policy == "skip" {
                return None;
            }
            // `shift_forward`: jump to 03:00 DST instant (which equals 02:00 standard -> UTC)
            return Some(base_day_ms + 2 * MS_PER_HOUR - rule.std_offset_minutes * MS_PER_MINUTE);
        }

        let fall_sunday = nth_sunday_of_month(y, 11, 1);
        if m == 11 && d == fall_sunday && hour == 1 {
            // 01:00..01:59 occurs twice: first in DST (std + 60m), then in standard
            let offset_min = if repeated_policy == "second_occurrence" {
                rule.std_offset_minutes
            } else {
                rule.std_offset_minutes + 60
            };
            return Some(wall_ms - offset_min * MS_PER_MINUTE);
        }
    }

    // Standard single-valued instant: test DST offset first, verify round-trip
    let cand_std = wall_ms - rule.std_offset_minutes * MS_PER_MINUTE;
    let actual_off = utc_offset_minutes_at(cand_std, rule);
    Some(wall_ms - actual_off * MS_PER_MINUTE)
}

fn in_quiet_hours(cur_hour: u8, start: Option<u8>, end: Option<u8>) -> bool {
    let (Some(s), Some(e)) = (start, end) else {
        return false;
    };
    if s == e {
        return false;
    }
    if s < e {
        cur_hour >= s && cur_hour < e
    } else {
        cur_hour >= s || cur_hour < e
    }
}

fn parse_ymd(s: &str) -> Option<(i32, u32, u32)> {
    let mut parts = s.split('-');
    let y = parts.next()?.parse::<i32>().ok()?;
    let m = parts.next()?.parse::<u32>().ok()?;
    let d = parts.next()?.parse::<u32>().ok()?;
    if !(1..=9999).contains(&y)
        || !(1..=12).contains(&m)
        || !(1..=31).contains(&d)
        || s != format!("{y:04}-{m:02}-{d:02}")
        || civil_from_days(days_from_civil(y, m, d)) != (y, m, d)
    {
        return None;
    }
    Some((y, m, d))
}

pub(crate) fn validate_due_local_date(s: &str) -> Result<(i32, u32, u32), ContractError> {
    parse_ymd(s).ok_or_else(|| {
        ContractError::InvalidState("due_local_date must be a valid Gregorian date (YYYY-MM-DD)".into())
    })
}

fn resolve_due_local_date(date: (i32, u32, u32), timezone: &str) -> Result<i64, ContractError> {
    let (y, m, d) = date;
    local_wall_to_utc_ms(y, m, d, 9, 0, timezone, "shift_forward", "first_occurrence").ok_or_else(
        || ContractError::InvalidState("could not resolve due_local_date at 09:00 local time".into()),
    )
}

fn propose_deterministic_title_and_date(
    raw_text: &str,
    owner_timezone: &str,
    now_ms: i64,
) -> (String, Option<String>, bool) {
    let trimmed = raw_text.trim().trim_end_matches('.');
    let title = if trimmed.len() > 80 {
        format!("{}...", &trimmed[..77])
    } else {
        trimmed.to_string()
    };

    let lower = raw_text.to_ascii_lowercase();
    let (y, m, d, cur_wd) = utc_ms_to_local_date_and_weekday(now_ms, owner_timezone);
    let cur_days = days_from_civil(y, m, d);

    // Check explicit YYYY-MM-DD token
    for tok in raw_text.split_whitespace() {
        let clean = tok.trim_matches(|c: char| !c.is_ascii_digit() && c != '-');
        if clean.len() == 10 && parse_ymd(clean).is_some() {
            return (title, Some(clean.to_string()), false);
        }
    }

    if lower.contains("tomorrow") {
        let (ny, nm, nd) = civil_from_days(cur_days + 1);
        return (title, Some(format!("{ny:04}-{nm:02}-{nd:02}")), false);
    }

    let weekdays = [
        ("sunday", 0u32),
        ("monday", 1),
        ("tuesday", 2),
        ("wednesday", 3),
        ("thursday", 4),
        ("friday", 5),
        ("saturday", 6),
    ];

    for (name, target_wd) in weekdays {
        let next_phrase = format!("next {name}");
        if lower.contains(&next_phrase) {
            // "next <weekday>": upcoming occurrence in the next calendar week (>= 1..=7 days out,
            // or +7 if same weekday; marked `date_ambiguous = true` so owner confirms the date §16.1).
            let mut delta = (7 + target_wd - cur_wd) % 7;
            if delta == 0 {
                delta = 7;
            }
            // If "next Friday" is spoken early in the week, advance to next week's Friday (+7 if < 3 days)
            let resolved_days = cur_days + i64::from(delta);
            let (ny, nm, nd) = civil_from_days(resolved_days);
            return (title, Some(format!("{ny:04}-{nm:02}-{nd:02}")), true);
        }
    }

    (title, None, false)
}
