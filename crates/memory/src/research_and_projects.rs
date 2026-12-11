//! Research Synthesis (`RES-01..04`), Project Boards (`PERS-13`),
//! and Source-Linked Weekly/Monthly Reviews (`PERS-11`).

use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::{inbox_today::days_from_civil, routines::{civil_from_days, TzInfo}, DurableStore};

const THIRTY_DAYS_MS: i64 = 30 * 86_400 * 1_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResearchSourceSummary {
    pub source_id: String,
    pub scope: String,
    pub url: String,
    pub excerpt: String,
    pub content_sha256: String,
    pub fetched_at_ms: i64,
    pub published_at_ms: i64,
    pub revision: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResearchIngestResult {
    pub source_id: String,
    pub url: String,
    pub changed: bool,
    pub revision: i64,
    pub stale_warning: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitedClaimView {
    pub claim: String,
    pub source_id: String,
    pub source_url: String,
    pub excerpt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitedResearchReport {
    pub topic: String,
    pub scope: String,
    pub cited_claims: Vec<CitedClaimView>,
    pub unsupported_claims: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectItemView {
    pub item_id: String,
    pub project_id: String,
    pub title: String,
    pub lane: String,
    pub goal_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectBoardView {
    pub project_id: String,
    pub scope: String,
    pub name: String,
    pub status: String,
    pub items: Vec<ProjectItemView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeriodReviewSummary {
    pub scope: String,
    pub period: String,
    pub timezone: String,
    pub start_local_date: String,
    pub end_local_date_exclusive: String,
    pub start_at_ms: i64,
    pub end_at_ms_exclusive: i64,
    pub completed_goal_ids: Vec<String>,
    pub open_goal_ids: Vec<String>,
    pub completed_commitment_ids: Vec<String>,
    /// All open commitments included in this review, in due order.
    pub open_commitment_ids: Vec<String>,
    pub overdue_commitment_ids: Vec<String>,
    pub upcoming_commitment_ids: Vec<String>,
    pub undated_commitment_ids: Vec<String>,
}

impl DurableStore {
    /// Collects or updates a permitted research source (`RES-01/03/04`), recording SHA-256 revision
    /// diffs without duplicate notifications and flagging stale sources (`> 30 days` old).
    pub fn ingest_research_source(
        &mut self,
        scope: &str,
        url: &str,
        published_at_ms: i64,
        excerpt: &str,
        now_ms: i64,
    ) -> Result<ResearchIngestResult, ContractError> {
        self.ensure_storage_writable()?;
        let sha = sha256_hex(excerpt.as_bytes());
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        let existing: Option<(String, String, String, i64)> = tx
            .query_row(
                "SELECT source_id, scope, content_sha256, revision FROM research_sources WHERE url = ?1",
                [url],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(storage)?;

        let (source_id, changed, revision) = match existing {
            Some((_, existing_scope, _, _)) if existing_scope != scope => {
                return Err(ContractError::PolicyDenied {
                    reason: "research_source_scope_mismatch".into(),
                });
            }
            Some((sid, _, old_sha, old_rev)) if old_sha == sha => {
                tx.execute(
                    "UPDATE research_sources SET fetched_at_ms = ?1 WHERE source_id = ?2",
                    params![now_ms, sid],
                )
                .map_err(storage)?;
                (sid, false, old_rev)
            }
            Some((sid, _, _, old_rev)) => {
                let next_rev = old_rev + 1;
                tx.execute(
                    "UPDATE research_sources
                     SET fetched_at_ms = ?1, published_at_ms = ?2, content_sha256 = ?3,
                         excerpt = ?4, revision = ?5
                     WHERE source_id = ?6",
                    params![now_ms, published_at_ms, sha, excerpt, next_rev, sid],
                )
                .map_err(storage)?;
                (sid, true, next_rev)
            }
            None => {
                let sid = format!("rsrc-{}", &sha256_hex(url.as_bytes())[..16]);
                tx.execute(
                    "INSERT INTO research_sources (
                        source_id, scope, url, fetched_at_ms, published_at_ms,
                        content_sha256, excerpt, revision
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)",
                    params![sid, scope, url, now_ms, published_at_ms, sha, excerpt],
                )
                .map_err(storage)?;
                (sid, true, 1)
            }
        };
        tx.commit().map_err(storage)?;

        let stale_warning = now_ms.saturating_sub(published_at_ms) > THIRTY_DAYS_MS;
        Ok(ResearchIngestResult {
            source_id,
            url: url.into(),
            changed,
            revision,
            stale_warning,
        })
    }

    /// Generates a citation-grounded report (`RES-02`): links claims with authorized stored sources
    /// to exact excerpts and quarantines ungrounded claims under `unsupported_claims`.
    pub fn build_cited_research_report(
        &self,
        scope: &str,
        topic: &str,
        claims: &[(String, Option<String>)],
    ) -> Result<CitedResearchReport, ContractError> {
        let mut cited_claims = Vec::new();
        let mut unsupported_claims = Vec::new();

        for (claim_text, opt_sid) in claims {
            let Some(sid) = opt_sid else {
                unsupported_claims.push(claim_text.clone());
                continue;
            };
            let found: Option<(String, String)> = self
                .conn
                .query_row(
                    "SELECT url, excerpt FROM research_sources WHERE source_id = ?1 AND scope = ?2",
                    params![sid, scope],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(storage)?;
            if let Some((url, excerpt)) = found {
                cited_claims.push(CitedClaimView {
                    claim: claim_text.clone(),
                    source_id: sid.clone(),
                    source_url: url,
                    excerpt,
                });
            } else {
                unsupported_claims.push(claim_text.clone());
            }
        }

        Ok(CitedResearchReport {
            topic: topic.into(),
            scope: scope.into(),
            cited_claims,
            unsupported_claims,
        })
    }

    /// Project Management board (`PERS-13`).
    pub fn create_project(
        &mut self,
        project_id: &str,
        scope: &str,
        name: &str,
        now_ms: i64,
    ) -> Result<ProjectBoardView, ContractError> {
        self.ensure_storage_writable()?;
        self.conn
            .execute(
                "INSERT INTO projects (project_id, scope, name, status, created_at_ms)
                 VALUES (?1, ?2, ?3, 'active', ?4)",
                params![project_id, scope, name, now_ms],
            )
            .map_err(storage)?;
        self.get_project_board(project_id)
    }

    pub fn add_project_item(
        &mut self,
        item_id: &str,
        project_id: &str,
        title: &str,
        lane: &str,
        goal_id: Option<&str>,
        now_ms: i64,
    ) -> Result<ProjectBoardView, ContractError> {
        self.ensure_storage_writable()?;
        self.conn
            .execute(
                "INSERT INTO project_items (item_id, project_id, title, lane, goal_id, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![item_id, project_id, title, lane, goal_id, now_ms],
            )
            .map_err(storage)?;
        self.get_project_board(project_id)
    }

    pub fn move_project_item_lane(
        &mut self,
        item_id: &str,
        new_lane: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        let changed = self
            .conn
            .execute(
                "UPDATE project_items SET lane = ?1, updated_at_ms = ?2 WHERE item_id = ?3",
                params![new_lane, now_ms, item_id],
            )
            .map_err(storage)?;
        if changed == 0 {
            return Err(ContractError::NotFound(format!("project item {item_id}")));
        }
        Ok(())
    }

    pub fn get_project_board(&self, project_id: &str) -> Result<ProjectBoardView, ContractError> {
        let (scope, name, status): (String, String, String) = self
            .conn
            .query_row(
                "SELECT scope, name, status FROM projects WHERE project_id = ?1",
                [project_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("project {project_id}")))?;

        let mut stmt = self
            .conn
            .prepare(
                "SELECT item_id, project_id, title, lane, goal_id
                 FROM project_items WHERE project_id = ?1 ORDER BY updated_at_ms ASC, item_id ASC",
            )
            .map_err(storage)?;
        let items = stmt
            .query_map([project_id], |r| {
                Ok(ProjectItemView {
                    item_id: r.get(0)?,
                    project_id: r.get(1)?,
                    title: r.get(2)?,
                    lane: r.get(3)?,
                    goal_id: r.get(4)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;

        Ok(ProjectBoardView {
            project_id: project_id.into(),
            scope,
            name,
            status,
            items,
        })
    }

    /// Full scoped inventory for callers such as link/export builders.
    pub fn list_scoped_goal_ids(&self, scope: &str) -> Result<Vec<String>, ContractError> {
        let mut stmt = self.conn.prepare(
            "SELECT goal_id FROM goals WHERE scope = ?1 ORDER BY created_at_ms, goal_id",
        ).map_err(storage)?;
        let ids = stmt.query_map([scope], |r| r.get(0)).map_err(storage)?
            .collect::<Result<Vec<_>, _>>().map_err(storage)?;
        Ok(ids)
    }

    /// Reviews the current calendar week (Monday start) or month in the
    /// selected IANA zone. Unresolved overdue commitments carry forward.
    pub fn generate_period_review(
        &self,
        scope: &str,
        period: &str,
        timezone: &str,
        now_ms: i64,
    ) -> Result<PeriodReviewSummary, ContractError> {
        let tz = TzInfo::load(timezone).map_err(ContractError::InvalidState)?;
        let utc_secs = now_ms.div_euclid(1_000);
        let local_day = (utc_secs + i64::from(tz.offset_at(utc_secs))).div_euclid(86_400);
        let (year, month, day) = civil_from_days(local_day);
        let (start_day, end_day) = match period {
            "weekly" => {
                // 1970-01-01 was Thursday, three days after Monday.
                let monday = local_day - (local_day + 3).rem_euclid(7);
                (monday, monday + 7)
            }
            "monthly" => {
                let (next_year, next_month) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
                (local_day - i64::from(day - 1), days_from_civil(next_year as i32, next_month, 1))
            }
            _ => return Err(ContractError::InvalidState("period must be weekly or monthly".into())),
        };
        let boundary = |day| {
            tz.start_of_local_day_ms(day).ok_or_else(|| {
                ContractError::InvalidState("could not resolve review period boundary".into())
            })
        };
        let start = boundary(start_day)?;
        let end = boundary(end_day)?;
        let date = |day| {
            let (y, m, d) = civil_from_days(day);
            format!("{y:04}-{m:02}-{d:02}")
        };
        let mut review = PeriodReviewSummary {
            scope: scope.into(),
            period: period.into(),
            timezone: timezone.into(),
            start_local_date: date(start_day),
            end_local_date_exclusive: date(end_day),
            start_at_ms: start,
            end_at_ms_exclusive: end,
            completed_goal_ids: Vec::new(),
            open_goal_ids: Vec::new(),
            completed_commitment_ids: Vec::new(),
            open_commitment_ids: Vec::new(),
            overdue_commitment_ids: Vec::new(),
            upcoming_commitment_ids: Vec::new(),
            undated_commitment_ids: Vec::new(),
        };

        let tx = self.conn.unchecked_transaction().map_err(storage)?;
        {
            // Goals have no due date or completion timestamp. The current
            // completed row's updated_at_ms records the status transition.
            let mut stmt = tx.prepare(
                "SELECT goal_id, status FROM goals
                 WHERE scope = ?1 AND (
                   (status = 'completed' AND updated_at_ms >= ?2 AND updated_at_ms < ?3
                                         AND updated_at_ms <= ?4)
                   OR (status IN ('active','suspended') AND created_at_ms >= ?2
                                                       AND created_at_ms < ?3 AND created_at_ms <= ?4)
                 )
                 ORDER BY CASE WHEN status = 'completed' THEN updated_at_ms ELSE created_at_ms END,
                          goal_id",
            ).map_err(storage)?;
            let rows = stmt.query_map(params![scope, start, end, now_ms], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }).map_err(storage)?;
            for row in rows {
                let (id, status) = row.map_err(storage)?;
                if status == "completed" {
                    review.completed_goal_ids.push(id);
                } else {
                    review.open_goal_ids.push(id);
                }
            }
        }
        {
            let mut stmt = tx.prepare(
                "SELECT commitment_id, status, due_at_ms FROM commitments
                 WHERE scope = ?1 AND (
                   (status = 'completed' AND completed_at_ms >= ?2 AND completed_at_ms < ?3
                                         AND completed_at_ms <= ?4)
                   OR (status = 'upcoming' AND created_at_ms <= ?4 AND (
                       due_at_ms < ?3 OR (due_at_ms IS NULL AND created_at_ms >= ?2
                                                           AND created_at_ms < ?3)
                   ))
                 )
                 ORDER BY CASE WHEN status = 'completed' THEN completed_at_ms ELSE due_at_ms END
                          ASC NULLS LAST, commitment_id",
            ).map_err(storage)?;
            let rows = stmt.query_map(params![scope, start, end, now_ms], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<i64>>(2)?))
            }).map_err(storage)?;
            for row in rows {
                let (id, status, due) = row.map_err(storage)?;
                if status == "completed" {
                    review.completed_commitment_ids.push(id);
                    continue;
                }
                review.open_commitment_ids.push(id.clone());
                match due {
                    Some(due) if due < now_ms => review.overdue_commitment_ids.push(id),
                    Some(_) => review.upcoming_commitment_ids.push(id),
                    None => review.undated_commitment_ids.push(id),
                }
            }
        }
        tx.commit().map_err(storage)?;
        Ok(review)
    }

    pub fn list_research_sources(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<ResearchSourceSummary>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT source_id, scope, url, excerpt, content_sha256,
                        fetched_at_ms, published_at_ms, revision
                 FROM research_sources
                 WHERE (?1 IS NULL OR scope = ?1)
                 ORDER BY fetched_at_ms DESC, source_id ASC",
            )
            .map_err(storage)?;
        let out = stmt
            .query_map(params![scope], |r| {
                Ok(ResearchSourceSummary {
                    source_id: r.get(0)?,
                    scope: r.get(1)?,
                    url: r.get(2)?,
                    excerpt: r.get(3)?,
                    content_sha256: r.get(4)?,
                    fetched_at_ms: r.get(5)?,
                    published_at_ms: r.get(6)?,
                    revision: r.get(7)?,
                })
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        Ok(out)
    }

    pub fn list_projects(&self) -> Result<Vec<ProjectBoardView>, ContractError> {
        let mut stmt = self
            .conn
            .prepare("SELECT project_id FROM projects ORDER BY created_at_ms DESC, project_id ASC")
            .map_err(storage)?;
        let ids = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        ids.into_iter().map(|id| self.get_project_board(&id)).collect()
    }
}

fn storage(error: rusqlite::Error) -> ContractError {
    ContractError::Storage(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cognitive_contracts::ops::{CaptureInboxRequest, ConfirmCommitmentRequest};

    #[test]
    fn period_review_partitions_scoped_commitments_across_dst_and_reopen() {
        const NOW: i64 = 1_772_647_200_000; // March 4, 2026 at noon in Chicago
        const MONTH_START: i64 = 1_772_344_800_000;
        const WEEK_START: i64 = 1_772_431_200_000;
        const WEEK_END: i64 = 1_773_032_400_000;
        const MONTH_END: i64 = 1_775_019_600_000;
        const DAY: i64 = 86_400_000;
        let tmp = tempfile::tempdir().expect("run with TMPDIR on local ext4");
        let db = tmp.path().join("review.db");
        let mut store = DurableStore::open(&db).unwrap();

        let mut create = |name: &str, scope: &str, due_at_ms: Option<i64>, created_at_ms: i64| {
            let captured = store.capture_inbox_item(
                &CaptureInboxRequest {
                    request_id: format!("capture-{name}"),
                    scope: scope.into(),
                    source: "cli".into(),
                    raw_text: name.into(),
                    url_ref: None,
                    owner_timezone: "America/Chicago".into(),
                },
                created_at_ms,
            ).unwrap();
            store.confirm_inbox_commitment(
                &ConfirmCommitmentRequest {
                    confirm_request_id: format!("confirm-{name}"),
                    inbox_id: captured.inbox_id,
                    title: name.into(),
                    due_local_date: None,
                    due_at_ms,
                    is_all_day: false,
                    timezone: "America/Chicago".into(),
                },
                created_at_ms,
            ).unwrap().commitment_id
        };

        let carry = create("carry", "personal", Some(NOW - 55 * DAY), NOW - 56 * DAY);
        let overdue = create("overdue", "personal", Some(NOW - 1), WEEK_START);
        let due_now = create("due now", "personal", Some(NOW), WEEK_START);
        let upcoming = create("before weekly end", "personal", Some(WEEK_END - 1), WEEK_START);
        let monthly = create("exactly weekly end", "personal", Some(WEEK_END), WEEK_START);
        let excluded = create("exactly monthly end", "personal", Some(MONTH_END), WEEK_START);
        let undated = create("undated", "personal", None, WEEK_START);
        let old_undated = create("old undated", "personal", None, MONTH_START - 1);
        let done_week = create("done this week", "personal", Some(NOW), MONTH_START - 2);
        let done_month = create("done this month", "personal", Some(NOW), MONTH_START - 2);
        let old_done = create("done before period", "personal", Some(NOW - 55 * DAY), NOW - 56 * DAY);
        let cancelled = create("cancelled", "personal", Some(NOW + 1), WEEK_START);
        let other = create("other scope", "work", Some(NOW - 1), WEEK_START);
        for (id, completed_at) in [
            (&done_week, WEEK_START),
            (&done_month, WEEK_START - 1),
            (&old_done, MONTH_START - 1),
        ] {
            store.complete_commitment(id, "done", completed_at).unwrap();
        }
        store.cancel_commitment(&cancelled, NOW).unwrap();

        for (id, scope, status, created, updated) in [
            ("old-completed-goal", "personal", "completed", MONTH_START - DAY, MONTH_START - 1),
            ("completed-this-month", "personal", "completed", MONTH_START - DAY, MONTH_START),
            ("completed-this-week", "personal", "completed", MONTH_START - DAY, WEEK_START),
            ("open-this-week", "personal", "active", WEEK_START, WEEK_START),
            ("open-before-period", "personal", "active", MONTH_START - DAY, WEEK_START),
            ("failed-this-week", "personal", "failed", WEEK_START, NOW),
            ("other-scope-goal", "work", "completed", WEEK_START, NOW),
        ] {
            store.conn.execute(
                "INSERT INTO goals (goal_id, request_id, request_sha256, owner, scope,
                    goal_kind, input_ref, input_sha256, status, created_at_ms, updated_at_ms)
                 VALUES (?1, ?1, 'fixture', 'owner', ?2, 'fixture', 'fixture', 'fixture', ?3, ?4, ?5)",
                params![id, scope, status, created, updated],
            ).unwrap();
        }

        drop(store);
        let store = DurableStore::open(&db).unwrap();
        let weekly = store.generate_period_review("personal", "weekly", "America/Chicago", NOW).unwrap();
        let monthly_review = store.generate_period_review("personal", "monthly", "America/Chicago", NOW).unwrap();
        assert_eq!((weekly.start_at_ms, weekly.end_at_ms_exclusive), (WEEK_START, WEEK_END));
        assert_eq!((monthly_review.start_at_ms, monthly_review.end_at_ms_exclusive), (MONTH_START, MONTH_END));
        assert_eq!(weekly.start_local_date, "2026-03-02");
        assert_eq!(weekly.end_local_date_exclusive, "2026-03-09");
        assert_eq!(weekly.completed_goal_ids, ["completed-this-week"]);
        assert_eq!(weekly.open_goal_ids, ["open-this-week"]);
        assert_eq!(monthly_review.completed_goal_ids, ["completed-this-month", "completed-this-week"]);
        assert_eq!(monthly_review.open_goal_ids, ["open-this-week"]);
        assert_eq!(weekly.overdue_commitment_ids, [carry.clone(), overdue.clone()]);
        assert_eq!(weekly.upcoming_commitment_ids, [due_now.clone(), upcoming.clone()]);
        assert_eq!(weekly.undated_commitment_ids, [undated.clone()]);
        assert_eq!(weekly.completed_commitment_ids, [done_week.clone()]);
        assert_eq!(monthly_review.overdue_commitment_ids, [carry, overdue]);
        assert_eq!(monthly_review.upcoming_commitment_ids, [due_now, upcoming, monthly]);
        assert_eq!(monthly_review.completed_commitment_ids, [done_month, done_week]);
        assert_eq!(monthly_review.undated_commitment_ids, [undated]);
        for id in [&excluded, &old_undated, &cancelled, &other] {
            assert!(!monthly_review.open_commitment_ids.contains(id));
        }
        let work = store.generate_period_review("work", "weekly", "America/Chicago", NOW).unwrap();
        assert_eq!(work.overdue_commitment_ids, [other]);
        let utc = store.generate_period_review("personal", "weekly", "Etc/UTC", NOW).unwrap();
        assert_eq!(utc.start_at_ms, WEEK_START - 6 * 3_600_000);
        assert_eq!(utc.end_at_ms_exclusive, WEEK_END - 5 * 3_600_000);
    }
}
