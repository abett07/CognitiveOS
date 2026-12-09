//! Context Compartments (`MEM-08`) and Connector Lifecycle Manager (`INT-01`).

use std::collections::BTreeSet;

use cognitive_contracts::ContractError;
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::{DurableStore, RetrievedMemory};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompartmentKind {
    Personal,
    Career,
    Project,
}

impl CompartmentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Personal => "personal",
            Self::Career => "career",
            Self::Project => "project",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, ContractError> {
        match raw {
            "personal" => Ok(Self::Personal),
            "career" => Ok(Self::Career),
            "project" => Ok(Self::Project),
            other => Err(ContractError::InvalidState(format!(
                "unknown compartment kind '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompartmentView {
    pub compartment_id: String,
    pub name: String,
    pub kind: CompartmentKind,
    pub scope: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectorView {
    pub connector_id: String,
    pub kind: String,
    pub display_name: String,
    pub scopes: Vec<String>,
    pub enabled: bool,
    pub revoked: bool,
    pub token_present: bool,
    pub last_health_status: Option<String>,
    pub last_health_ms: Option<i64>,
}

impl DurableStore {
    pub fn create_compartment(
        &mut self,
        compartment_id: &str,
        name: &str,
        kind: CompartmentKind,
        scope: &str,
        now_ms: i64,
    ) -> Result<CompartmentView, ContractError> {
        if compartment_id.trim().is_empty() || name.trim().is_empty() || scope.trim().is_empty() {
            return Err(ContractError::InvalidState(
                "compartment_id, name, and scope must be non-empty".into(),
            ));
        }
        self.ensure_storage_writable()?;
        self.conn
            .execute(
                "INSERT INTO compartments (compartment_id, name, kind, scope, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![compartment_id, name, kind.as_str(), scope, now_ms],
            )
            .map_err(storage)?;
        Ok(CompartmentView {
            compartment_id: compartment_id.into(),
            name: name.into(),
            kind,
            scope: scope.into(),
        })
    }

    /// Explicitly grants `from_id` read visibility into `to_id`'s compartment scope (`MEM-08`).
    pub fn grant_compartment_read(
        &mut self,
        from_id: &str,
        to_id: &str,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        if from_id == to_id {
            return Err(ContractError::InvalidState(
                "self-grant on compartment is redundant".into(),
            ));
        }
        self.ensure_storage_writable()?;
        self.conn
            .execute(
                "INSERT INTO compartment_grants (from_compartment_id, to_compartment_id, granted_at_ms)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(from_compartment_id, to_compartment_id) DO UPDATE SET
                     granted_at_ms = excluded.granted_at_ms",
                params![from_id, to_id, now_ms],
            )
            .map_err(storage)?;
        Ok(())
    }

    pub fn revoke_compartment_read(
        &mut self,
        from_id: &str,
        to_id: &str,
    ) -> Result<(), ContractError> {
        self.conn
            .execute(
                "DELETE FROM compartment_grants
                 WHERE from_compartment_id = ?1 AND to_compartment_id = ?2",
                params![from_id, to_id],
            )
            .map_err(storage)?;
        Ok(())
    }

    /// Returns own compartment scope plus explicitly granted target scopes (zero cross-scope
    /// disclosure by default).
    pub fn authorized_scopes_for_compartment(
        &self,
        compartment_id: &str,
    ) -> Result<Vec<String>, ContractError> {
        let own_scope: String = self
            .conn
            .query_row(
                "SELECT scope FROM compartments WHERE compartment_id = ?1",
                [compartment_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("compartment {compartment_id}")))?;

        let mut stmt = self
            .conn
            .prepare(
                "SELECT c.scope
                 FROM compartment_grants g
                 JOIN compartments c ON c.compartment_id = g.to_compartment_id
                 WHERE g.from_compartment_id = ?1
                 ORDER BY c.scope ASC",
            )
            .map_err(storage)?;
        let granted = stmt
            .query_map([compartment_id], |r| r.get::<_, String>(0))
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;

        let mut scopes = BTreeSet::from([own_scope]);
        scopes.extend(granted);
        Ok(scopes.into_iter().collect())
    }

    pub fn search_compartment_memories(
        &self,
        compartment_id: &str,
        query: &str,
        limit: usize,
        now_ms: i64,
    ) -> Result<Vec<RetrievedMemory>, ContractError> {
        let scopes = self.authorized_scopes_for_compartment(compartment_id)?;
        let scope_refs: Vec<&str> = scopes.iter().map(String::as_str).collect();
        let allow_career: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM compartments WHERE compartment_id = ?1 AND kind = 'career'
                 ) OR EXISTS(
                    SELECT 1 FROM compartment_grants g
                    JOIN compartments c ON c.compartment_id = g.to_compartment_id
                    WHERE g.from_compartment_id = ?1 AND c.kind = 'career'
                 )",
                [compartment_id],
                |r| r.get(0),
            )
            .map_err(storage)?;
        self.search_memory_scoped(query, &scope_refs, allow_career, now_ms, limit)
    }

    /// Installs a connector disabled by default (`INT-01`).
    pub fn install_connector(
        &mut self,
        connector_id: &str,
        kind: &str,
        display_name: &str,
        scopes: &[String],
        token_ref: Option<&str>,
        now_ms: i64,
    ) -> Result<ConnectorView, ContractError> {
        if connector_id.trim().is_empty() || kind.trim().is_empty() || display_name.trim().is_empty()
        {
            return Err(ContractError::InvalidState(
                "connector_id, kind, and display_name must be non-empty".into(),
            ));
        }
        self.ensure_storage_writable()?;
        let scopes_json = serde_json::to_string(scopes)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO connectors (
                    connector_id, kind, display_name, scopes_json,
                    enabled, revoked, token_ref, created_at_ms, updated_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, 0, 0, ?5, ?6, ?6)",
                params![connector_id, kind, display_name, scopes_json, token_ref, now_ms],
            )
            .map_err(storage)?;
        self.get_connector(connector_id)
    }

    pub fn set_connector_enabled(
        &mut self,
        connector_id: &str,
        enabled: bool,
        now_ms: i64,
    ) -> Result<ConnectorView, ContractError> {
        self.ensure_storage_writable()?;
        let existing = self.get_connector(connector_id)?;
        if enabled && existing.revoked {
            return Err(ContractError::PolicyDenied {
                reason: format!("cannot enable revoked connector '{connector_id}'"),
            });
        }
        self.conn
            .execute(
                "UPDATE connectors SET enabled = ?1, updated_at_ms = ?2 WHERE connector_id = ?3",
                params![i32::from(enabled), now_ms, connector_id],
            )
            .map_err(storage)?;
        self.get_connector(connector_id)
    }

    pub fn record_connector_health(
        &mut self,
        connector_id: &str,
        status: &str,
        now_ms: i64,
    ) -> Result<ConnectorView, ContractError> {
        self.ensure_storage_writable()?;
        let changed = self
            .conn
            .execute(
                "UPDATE connectors
                 SET last_health_status = ?1, last_health_ms = ?2, updated_at_ms = ?2
                 WHERE connector_id = ?3",
                params![status, now_ms, connector_id],
            )
            .map_err(storage)?;
        if changed == 0 {
            return Err(ContractError::NotFound(format!("connector {connector_id}")));
        }
        self.get_connector(connector_id)
    }

    /// Revokes a connector, disabling it and scrubbing local token references (`INT-01`).
    pub fn revoke_connector(
        &mut self,
        connector_id: &str,
        now_ms: i64,
    ) -> Result<ConnectorView, ContractError> {
        self.ensure_storage_writable()?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        let changed = tx
            .execute(
                "UPDATE connectors
                 SET enabled = 0,
                     revoked = 1,
                     token_ref = NULL,
                     last_health_status = 'revoked',
                     last_health_ms = ?1,
                     updated_at_ms = ?1
                 WHERE connector_id = ?2",
                params![now_ms, connector_id],
            )
            .map_err(storage)?;
        if changed == 0 {
            return Err(ContractError::NotFound(format!("connector {connector_id}")));
        }
        tx.commit().map_err(storage)?;
        self.get_connector(connector_id)
    }

    pub fn get_connector(&self, connector_id: &str) -> Result<ConnectorView, ContractError> {
        self.conn
            .query_row(
                "SELECT connector_id, kind, display_name, scopes_json,
                        enabled <> 0, revoked <> 0, token_ref IS NOT NULL,
                        last_health_status, last_health_ms
                 FROM connectors
                 WHERE connector_id = ?1",
                [connector_id],
                |r| {
                    let scopes_json: String = r.get(3)?;
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        scopes_json,
                        r.get::<_, bool>(4)?,
                        r.get::<_, bool>(5)?,
                        r.get::<_, bool>(6)?,
                        r.get::<_, Option<String>>(7)?,
                        r.get::<_, Option<i64>>(8)?,
                    ))
                },
            )
            .optional()
            .map_err(storage)?
            .ok_or_else(|| ContractError::NotFound(format!("connector {connector_id}")))
            .and_then(
                |(id, kind, display_name, scopes_json, enabled, revoked, token_present, hs, hm)| {
                    let scopes: Vec<String> = serde_json::from_str(&scopes_json)
                        .map_err(|e| ContractError::Serialization(e.to_string()))?;
                    Ok(ConnectorView {
                        connector_id: id,
                        kind,
                        display_name,
                        scopes,
                        enabled,
                        revoked,
                        token_present,
                        last_health_status: hs,
                        last_health_ms: hm,
                    })
                },
            )
    }

    pub fn list_compartments(&self) -> Result<Vec<CompartmentView>, ContractError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT compartment_id, name, kind, scope
                 FROM compartments
                 ORDER BY compartment_id ASC",
            )
            .map_err(storage)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        rows.into_iter()
            .map(|(compartment_id, name, kind_raw, scope)| {
                Ok(CompartmentView {
                    compartment_id,
                    name,
                    kind: CompartmentKind::parse(&kind_raw)?,
                    scope,
                })
            })
            .collect()
    }

    pub fn list_connectors(&self) -> Result<Vec<ConnectorView>, ContractError> {
        let mut stmt = self
            .conn
            .prepare("SELECT connector_id FROM connectors ORDER BY connector_id ASC")
            .map_err(storage)?;
        let ids = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(storage)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage)?;
        ids.into_iter().map(|id| self.get_connector(&id)).collect()
    }
}

fn storage(error: rusqlite::Error) -> ContractError {
    ContractError::Storage(error.to_string())
}
