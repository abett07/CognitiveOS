//! Verified binary workbook envelopes in the existing artifact workspace.

use cognitive_contracts::{sha256_hex, ContractError};
use serde::{Deserialize, Serialize};

pub const WORKBOOK_MIME: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
pub const WORKBOOK_PREFIX: &str = "xlsx-task-";

#[derive(Debug, Serialize, Deserialize)]
pub struct Workbook {
    pub mime_type: String,
    pub byte_len: usize,
    pub sha256: String,
    pub source_sha256: String,
    pub skill_version: String,
    pub recipe_sha256: String,
    pub verifier: String,
    pub verified_cells: usize,
    bytes_hex: String,
}

impl Workbook {
    pub fn new(bytes: &[u8], source_sha256: String, recipe_sha256: String, verified_cells: usize) -> Self {
        Self {
            mime_type: WORKBOOK_MIME.into(), byte_len: bytes.len(), sha256: sha256_hex(bytes),
            source_sha256, skill_version: cognitive_contracts::TABLE_SKILL_VERSION.into(),
            recipe_sha256, verifier: "python3_stdlib_zipfile_xml".into(), verified_cells,
            bytes_hex: bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
        }
    }

    pub fn bytes(&self) -> Result<Vec<u8>, ContractError> {
        let bad = || ContractError::InvalidState("invalid workspace workbook bytes".into());
        if self.byte_len > 524_288 || self.bytes_hex.len() != self.byte_len * 2
            || !self.bytes_hex.is_ascii()
        {
            return Err(bad());
        }
        let bytes = (0..self.bytes_hex.len()).step_by(2)
            .map(|index| u8::from_str_radix(&self.bytes_hex[index..index+2], 16).map_err(|_| bad()))
            .collect::<Result<Vec<_>, _>>()?;
        if sha256_hex(&bytes) != self.sha256 {
            return Err(bad());
        }
        Ok(bytes)
    }
}

/// Dashboard summaries are projected in SQLite; the signed listing never loads
/// or renders the workbook's hex envelope.
#[derive(Debug)]
pub struct WorkbookListing {
    pub artifact_id: String,
    pub byte_len: i64,
    pub source_sha256: String,
    pub skill_version: String,
    pub recipe_sha256: String,
    pub verifier: String,
    pub verified_cells: i64,
}

impl crate::DurableStore {
    pub fn list_dashboard_workbooks(&self, scope: Option<&str>) -> Result<Vec<WorkbookListing>, ContractError> {
        let storage = |err: rusqlite::Error| ContractError::Storage(err.to_string());
        let mut query = self.conn.prepare(
            "SELECT artifact_id, json_extract(content,'$.byte_len'),
                    json_extract(content,'$.source_sha256'), json_extract(content,'$.skill_version'),
                    json_extract(content,'$.recipe_sha256'), json_extract(content,'$.verifier'),
                    json_extract(content,'$.verified_cells')
               FROM workspace_artifacts
              WHERE status = 'verified' AND format = ?2 AND substr(artifact_id,1,10) = 'xlsx-task-'
                AND (?1 IS NULL OR scope = ?1) AND json_valid(content)
              ORDER BY updated_at_ms DESC, artifact_id ASC LIMIT 100",
        ).map_err(storage)?;
        let rows = query.query_map(rusqlite::params![scope, WORKBOOK_MIME], |r| Ok(WorkbookListing {
            artifact_id: r.get(0)?, byte_len: r.get(1)?, source_sha256: r.get(2)?,
            skill_version: r.get(3)?, recipe_sha256: r.get(4)?, verifier: r.get(5)?,
            verified_cells: r.get(6)?,
        })).map_err(storage)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(storage)
    }

    pub fn workspace_workbook(&self, artifact_id: &str, scope: &str) -> Result<Workbook, ContractError> {
        let item = self.get_workspace_artifact(artifact_id)?;
        if item.scope != scope || item.status != "verified" || item.format != WORKBOOK_MIME
            || !artifact_id.starts_with(WORKBOOK_PREFIX)
        {
            return Err(ContractError::NotFound("verified workbook in scope".into()));
        }
        let workbook: Workbook = serde_json::from_str(&item.content)
            .map_err(|error| ContractError::Serialization(error.to_string()))?;
        if item.content_sha256 != workbook.sha256 {
            return Err(ContractError::InvalidState("workbook digest does not match workspace".into()));
        }
        Ok(workbook)
    }
}
