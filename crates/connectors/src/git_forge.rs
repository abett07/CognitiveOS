//! Opt-in read-only-by-default GitHub / Gitea REST issue adapter (`INT-07`).

use cognitive_contracts::ContractError;
use cognitive_memory::research_and_projects::ResearchIngestResult;
use cognitive_memory::DurableStore;
use serde::{Deserialize, Serialize};

use crate::{
    build_client, check_connector_action, read_bounded_text, resolve_url, validate_allowed_url,
    ConnectorHttpConfig,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeIssue {
    pub number: u64,
    pub title: String,
    pub html_url: String,
    #[serde(default)]
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitIssueSyncReport {
    pub fetched: usize,
    pub ingested: Vec<ResearchIngestResult>,
}

pub fn sync_repo_issues(
    store: &mut DurableStore,
    cfg: &ConnectorHttpConfig,
    owner: &str,
    repo: &str,
    scope: &str,
    now_ms: i64,
) -> Result<GitIssueSyncReport, ContractError> {
    check_connector_action(store, cfg, scope, false, false, None)?;
    let url = resolve_url(&cfg.base_url, &format!("repos/{owner}/{repo}/issues"));
    validate_allowed_url(&url, &cfg.allowed_hosts)?;

    let client = build_client(cfg.timeout_ms)?;
    let mut req = client.get(&url).header("User-Agent", "CognitiveOS-v3");
    if let Some(tok) = &cfg.auth_token {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .map_err(|e| ContractError::Storage(format!("git_forge GET '{url}': {e}")))?;
    let raw = read_bounded_text(resp, cfg.max_response_bytes)?;
    let issues: Vec<ForgeIssue> =
        serde_json::from_str(&raw).map_err(|e| ContractError::Serialization(e.to_string()))?;

    let mut ingested = Vec::with_capacity(issues.len());
    for iss in &issues {
        let excerpt = format!("#{} [{}] {}", iss.number, iss.state, iss.title);
        let res = store.ingest_research_source(scope, &iss.html_url, now_ms, &excerpt, now_ms)?;
        ingested.push(res);
    }
    store.record_connector_health(
        &cfg.connector_id,
        &format!("ok:issues:{}", issues.len()),
        now_ms,
    )?;

    Ok(GitIssueSyncReport {
        fetched: issues.len(),
        ingested,
    })
}

pub fn post_issue_comment(
    store: &mut DurableStore,
    cfg: &ConnectorHttpConfig,
    owner: &str,
    repo: &str,
    issue_number: u64,
    scope: &str,
    body_text: &str,
    explicit_approval_ref: Option<&str>,
    now_ms: i64,
) -> Result<serde_json::Value, ContractError> {
    check_connector_action(store, cfg, scope, true, false, explicit_approval_ref)?;
    let url = resolve_url(
        &cfg.base_url,
        &format!("repos/{owner}/{repo}/issues/{issue_number}/comments"),
    );
    validate_allowed_url(&url, &cfg.allowed_hosts)?;

    let client = build_client(cfg.timeout_ms)?;
    let mut req = client
        .post(&url)
        .header("User-Agent", "CognitiveOS-v3")
        .json(&serde_json::json!({ "body": body_text }));
    if let Some(tok) = &cfg.auth_token {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .map_err(|e| ContractError::Storage(format!("git_forge POST '{url}': {e}")))?;
    let raw = read_bounded_text(resp, cfg.max_response_bytes)?;
    let val: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| ContractError::Serialization(e.to_string()))?;
    store.record_connector_health(&cfg.connector_id, "ok:comment_posted", now_ms)?;
    Ok(val)
}
