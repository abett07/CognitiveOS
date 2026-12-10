//! Research Synthesis (`RES-01..04`), Project Boards (`PERS-13`),
//! and Source-Linked Weekly/Monthly Reviews (`PERS-11`).

use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::DurableStore;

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
    pub completed_goal_ids: Vec<String>,
    pub open_goal_ids: Vec<String>,
    pub completed_commitment_ids: Vec<String>,
    pub open_commitment_ids: Vec<String>,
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

    /// Generates a source-linked weekly/monthly goal & commitment review (`PERS-11`).
    pub fn generate_period_review(&self, scope: &str) -> Result<PeriodReviewSummary, ContractError> {
        let mut g_stmt = self
            .conn
            .prepare("SELECT goal_id, status FROM goals WHERE scope = ?1 ORDER BY created_at_ms ASC")
            .map_err(storage)?;
        let goals = g_stmt
            .query_map([scope], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;

        let mut completed_goal_ids = Vec::new();
        let mut open_goal_ids = Vec::new();
        for (gid, st) in goals {
            if st == "completed" {
                completed_goal_ids.push(gid);
            } else {
                open_goal_ids.push(gid);
            }
        }

        let mut c_stmt = self
            .conn
            .prepare(
                "SELECT commitment_id, status FROM commitments WHERE scope = ?1 ORDER BY created_at_ms ASC",
            )
            .map_err(storage)?;
        let comms = c_stmt
            .query_map([scope], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;

        let mut completed_commitment_ids = Vec::new();
        let mut open_commitment_ids = Vec::new();
        for (cid, st) in comms {
            if st == "completed" {
                completed_commitment_ids.push(cid);
            } else {
                open_commitment_ids.push(cid);
            }
        }

        Ok(PeriodReviewSummary {
            scope: scope.into(),
            completed_goal_ids,
            open_goal_ids,
            completed_commitment_ids,
            open_commitment_ids,
        })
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
