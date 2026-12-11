//! Incremental Connector Sync Engine (`INT-02`), Synthetic Email/Calendar Assistants
//! (`PERS-01`, `PERS-02`), and Quiet-Hours Notification Center (`PERS-12`).

use cognitive_contracts::ops::CaptureInboxRequest;
use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::DurableStore;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyntheticEmailMessage {
    pub delivery_id: String,
    pub from_addr: String,
    pub subject: String,
    pub action_summary: String,
    pub suggested_reply_draft: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailSyncReport {
    pub processed: usize,
    pub duplicates_skipped: usize,
    pub inbox_ids: Vec<String>,
    pub draft_replies: Vec<String>,
    pub cursor: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyntheticCalendarEvent {
    pub delivery_id: String,
    pub external_id: String,
    pub title: String,
    pub start_at_ms: i64,
    pub end_at_ms: i64,
    pub timezone: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarSyncReport {
    pub processed: usize,
    pub duplicates_skipped: usize,
    pub inbox_ids: Vec<String>,
    pub conflicts: Vec<(String, String)>,
    pub cursor: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationView {
    pub notification_id: String,
    pub scope: String,
    pub title: String,
    pub body: String,
    pub status: String,
    pub created_at_ms: i64,
    pub acked_at_ms: Option<i64>,
    /// Server time of the dismiss (Phase 3 slice A); `None` unless
    /// `status == "dismissed"`.
    pub dismissed_at_ms: Option<i64>,
}

pub(crate) fn in_quiet_hours(hour: u8, start: u8, end: u8) -> bool {
    if start < end {
        (start..end).contains(&hour)
    } else if start > end {
        hour >= start || hour < end
    } else {
        false
    }
}

impl DurableStore {
    fn require_active_connector(&self, connector_id: &str) -> Result<(), ContractError> {
        let conn_view = self.get_connector(connector_id)?;
        if conn_view.revoked || !conn_view.enabled {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "connector '{connector_id}' is not active (enabled={}, revoked={})",
                    conn_view.enabled, conn_view.revoked
                ),
            });
        }
        Ok(())
    }

    pub fn get_connector_cursor(&self, connector_id: &str) -> Result<Option<String>, ContractError> {
        self.conn
            .query_row(
                "SELECT cursor_token FROM connector_sync_cursors WHERE connector_id = ?1",
                [connector_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)
    }

    /// Incrementally syncs synthetic emails into inspectable Inbox items + draft replies
    /// (never auto-sends) with restart-safe delivery deduplication and cursor advancement.
    pub fn sync_synthetic_email_batch(
        &mut self,
        connector_id: &str,
        scope: &str,
        next_cursor: &str,
        messages: &[SyntheticEmailMessage],
        owner_tz: &str,
        now_ms: i64,
    ) -> Result<EmailSyncReport, ContractError> {
        self.ensure_storage_writable()?;
        self.require_active_connector(connector_id)?;

        let mut processed = 0usize;
        let mut duplicates_skipped = 0usize;
        let mut inbox_ids = Vec::new();
        let mut draft_replies = Vec::new();

        for (idx, msg) in messages.iter().enumerate() {
            let already: bool = self
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM connector_deliveries WHERE connector_id = ?1 AND delivery_id = ?2)",
                    params![connector_id, msg.delivery_id],
                    |r| r.get(0),
                )
                .map_err(storage)?;
            if already {
                duplicates_skipped += 1;
                continue;
            }

            let inbox = self.capture_inbox_item(
                &CaptureInboxRequest {
                    request_id: format!("sync-email:{connector_id}:{}", msg.delivery_id),
                    scope: scope.into(),
                    source: format!("email:{connector_id}"),
                    raw_text: format!(
                        "[From {}] {} — {}",
                        msg.from_addr, msg.subject, msg.action_summary
                    ),
                    url_ref: None,
                    owner_timezone: owner_tz.into(),
                },
                now_ms + idx as i64,
            )?;

            let payload_sha = sha256_hex(
                format!("{}:{}:{}", msg.delivery_id, msg.subject, msg.action_summary).as_bytes(),
            );
            self.conn
                .execute(
                    "INSERT INTO connector_deliveries (
                        connector_id, delivery_id, source_kind, payload_sha256, received_at_ms, linked_inbox_id
                     ) VALUES (?1, ?2, 'email', ?3, ?4, ?5)",
                    params![
                        connector_id,
                        msg.delivery_id,
                        payload_sha,
                        now_ms + idx as i64,
                        inbox.inbox_id
                    ],
                )
                .map_err(storage)?;

            inbox_ids.push(inbox.inbox_id);
            draft_replies.push(msg.suggested_reply_draft.clone());
            processed += 1;
        }

        self.upsert_sync_cursor(connector_id, next_cursor, processed, now_ms)?;
        Ok(EmailSyncReport {
            processed,
            duplicates_skipped,
            inbox_ids,
            draft_replies,
            cursor: next_cursor.into(),
        })
    }

    /// Incrementally syncs calendar events, creates inspectable Inbox items, detects overlapping
    /// time conflicts across all stored events, and advances cursor safely across duplicates/restarts.
    pub fn sync_synthetic_calendar_batch(
        &mut self,
        connector_id: &str,
        scope: &str,
        next_cursor: &str,
        events: &[SyntheticCalendarEvent],
        owner_tz: &str,
        now_ms: i64,
    ) -> Result<CalendarSyncReport, ContractError> {
        self.ensure_storage_writable()?;
        self.require_active_connector(connector_id)?;

        let mut processed = 0usize;
        let mut duplicates_skipped = 0usize;
        let mut inbox_ids = Vec::new();

        for (idx, ev) in events.iter().enumerate() {
            if ev.end_at_ms <= ev.start_at_ms {
                return Err(ContractError::InvalidState(format!(
                    "calendar event '{}' has end_at_ms <= start_at_ms",
                    ev.external_id
                )));
            }
            let already: bool = self
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM connector_deliveries WHERE connector_id = ?1 AND delivery_id = ?2)",
                    params![connector_id, ev.delivery_id],
                    |r| r.get(0),
                )
                .map_err(storage)?;
            if already {
                duplicates_skipped += 1;
                continue;
            }

            let event_id = format!("cal-{}", &sha256_hex(ev.external_id.as_bytes())[..16]);
            self.conn
                .execute(
                    "INSERT INTO calendar_events (
                        event_id, connector_id, external_id, title, start_at_ms, end_at_ms, timezone, updated_at_ms
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT(external_id) DO UPDATE SET
                         title = excluded.title,
                         start_at_ms = excluded.start_at_ms,
                         end_at_ms = excluded.end_at_ms,
                         timezone = excluded.timezone,
                         updated_at_ms = excluded.updated_at_ms",
                    params![
                        event_id,
                        connector_id,
                        ev.external_id,
                        ev.title,
                        ev.start_at_ms,
                        ev.end_at_ms,
                        ev.timezone,
                        now_ms + idx as i64
                    ],
                )
                .map_err(storage)?;

            let inbox = self.capture_inbox_item(
                &CaptureInboxRequest {
                    request_id: format!("sync-cal:{connector_id}:{}", ev.delivery_id),
                    scope: scope.into(),
                    source: format!("calendar:{connector_id}"),
                    raw_text: format!("Calendar event: {} ({})", ev.title, ev.timezone),
                    url_ref: None,
                    owner_timezone: owner_tz.into(),
                },
                now_ms + idx as i64,
            )?;

            let payload_sha = sha256_hex(
                format!("{}:{}:{}", ev.external_id, ev.start_at_ms, ev.end_at_ms).as_bytes(),
            );
            self.conn
                .execute(
                    "INSERT INTO connector_deliveries (
                        connector_id, delivery_id, source_kind, payload_sha256, received_at_ms, linked_inbox_id
                     ) VALUES (?1, ?2, 'calendar', ?3, ?4, ?5)",
                    params![
                        connector_id,
                        ev.delivery_id,
                        payload_sha,
                        now_ms + idx as i64,
                        inbox.inbox_id
                    ],
                )
                .map_err(storage)?;

            inbox_ids.push(inbox.inbox_id);
            processed += 1;
        }

        self.upsert_sync_cursor(connector_id, next_cursor, processed, now_ms)?;
        let conflicts = self.detect_calendar_conflicts()?;

        Ok(CalendarSyncReport {
            processed,
            duplicates_skipped,
            inbox_ids,
            conflicts,
            cursor: next_cursor.into(),
        })
    }

    pub fn detect_calendar_conflicts(&self) -> Result<Vec<(String, String)>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT external_id, start_at_ms, end_at_ms
                 FROM calendar_events
                 ORDER BY start_at_ms ASC, external_id ASC",
            )
            .map_err(storage)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;

        let mut conflicts = Vec::new();
        for i in 0..rows.len() {
            for j in (i + 1)..rows.len() {
                if rows[j].1 >= rows[i].2 {
                    break;
                }
                conflicts.push((rows[i].0.clone(), rows[j].0.clone()));
            }
        }
        Ok(conflicts)
    }

    fn upsert_sync_cursor(
        &mut self,
        connector_id: &str,
        next_cursor: &str,
        added_deliveries: usize,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.conn
            .execute(
                "INSERT INTO connector_sync_cursors (connector_id, cursor_token, last_sync_ms, deliveries_seen)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(connector_id) DO UPDATE SET
                     cursor_token = excluded.cursor_token,
                     last_sync_ms = excluded.last_sync_ms,
                     deliveries_seen = connector_sync_cursors.deliveries_seen + excluded.deliveries_seen",
                params![connector_id, next_cursor, now_ms, added_deliveries as i64],
            )
            .map_err(storage)?;
        Ok(())
    }

    /// Notification delivery center (`PERS-12`): respects quiet hours and records delivery/ack state.
    pub fn enqueue_notification(
        &mut self,
        scope: &str,
        title: &str,
        body: &str,
        local_hour: u8,
        quiet_hours: Option<(u8, u8)>,
        now_ms: i64,
    ) -> Result<NotificationView, ContractError> {
        self.ensure_storage_writable()?;
        let nid = self.next_id("notif", now_ms, &format!("{scope}:{title}"));
        let deferred = quiet_hours.is_some_and(|(s, e)| in_quiet_hours(local_hour, s, e));
        let status = if deferred {
            "deferred_quiet_hours"
        } else {
            "delivered"
        };
        let (qs, qe) = quiet_hours
            .map(|(s, e)| (Some(i64::from(s)), Some(i64::from(e))))
            .unwrap_or((None, None));
        self.conn
            .execute(
                "INSERT INTO notifications (
                    notification_id, scope, title, body, status, quiet_start_hour, quiet_end_hour, created_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![nid, scope, title, body, status, qs, qe, now_ms],
            )
            .map_err(storage)?;
        self.get_notification(&nid)
    }

    pub fn acknowledge_notification(
        &mut self,
        notification_id: &str,
        now_ms: i64,
    ) -> Result<NotificationView, ContractError> {
        self.ensure_storage_writable()?;
        let changed = self
            .conn
            .execute(
                "UPDATE notifications SET status = 'acknowledged', acked_at_ms = ?1 WHERE notification_id = ?2",
                params![now_ms, notification_id],
            )
            .map_err(storage)?;
        if changed == 0 {
            return Err(ContractError::NotFound(format!(
                "notification {notification_id}"
            )));
        }
        self.get_notification(notification_id)
    }

    /// Dismisses a notification (Phase 3 slice A; the `dismissed` state was
    /// added by migration 0018). Like acknowledge, this is a plain status
    /// transition with no state guard: dismissing an already-acknowledged
    /// notification moves it to `dismissed`, mirroring acknowledge's
    /// behaviour. Unknown id -> 404.
    pub fn dismiss_notification(
        &mut self,
        notification_id: &str,
        now_ms: i64,
    ) -> Result<NotificationView, ContractError> {
        self.ensure_storage_writable()?;
        let changed = self
            .conn
            .execute(
                "UPDATE notifications SET status = 'dismissed', dismissed_at_ms = ?1 WHERE notification_id = ?2",
                params![now_ms, notification_id],
            )
            .map_err(storage)?;
        if changed == 0 {
            return Err(ContractError::NotFound(format!(
                "notification {notification_id}"
            )));
        }
        self.get_notification(notification_id)
    }

    pub fn get_notification(&self, notification_id: &str) -> Result<NotificationView, ContractError> {
        self.conn
            .query_row(
                "SELECT notification_id, scope, title, body, status, created_at_ms, acked_at_ms, dismissed_at_ms
                 FROM notifications
                 WHERE notification_id = ?1",
                [notification_id],
                |r| {
                    Ok(NotificationView {
                        notification_id: r.get(0)?,
                        scope: r.get(1)?,
                        title: r.get(2)?,
                        body: r.get(3)?,
                        status: r.get(4)?,
                        created_at_ms: r.get(5)?,
                        acked_at_ms: r.get(6)?,
                        dismissed_at_ms: r.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("notification {notification_id}")))
    }

    pub fn list_notifications(&self, limit: usize) -> Result<Vec<NotificationView>, ContractError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT notification_id, scope, title, body, status, created_at_ms, acked_at_ms, dismissed_at_ms
                 FROM notifications
                 ORDER BY created_at_ms DESC, notification_id ASC
                 LIMIT ?1",
            )
            .map_err(storage)?;
        let out = stmt
            .query_map([limit as i64], |r| {
                Ok(NotificationView {
                    notification_id: r.get(0)?,
                    scope: r.get(1)?,
                    title: r.get(2)?,
                    body: r.get(3)?,
                    status: r.get(4)?,
                    created_at_ms: r.get(5)?,
                    acked_at_ms: r.get(6)?,
                    dismissed_at_ms: r.get(7)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }
}

fn storage(error: rusqlite::Error) -> ContractError {
    ContractError::Storage(error.to_string())
}
