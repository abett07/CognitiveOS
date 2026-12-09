//! Opt-in read-only-by-default Home Assistant REST adapter (`INT-12`).

use cognitive_contracts::ContractError;
use cognitive_memory::DurableStore;
use serde::{Deserialize, Serialize};

use crate::{
    build_client, check_connector_action, read_bounded_text, resolve_url, validate_allowed_url,
    ConnectorHttpConfig,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HaEntityState {
    pub entity_id: String,
    pub state: String,
    #[serde(default)]
    pub attributes: serde_json::Value,
}

pub fn fetch_entity_states(
    store: &mut DurableStore,
    cfg: &ConnectorHttpConfig,
    scope: &str,
    now_ms: i64,
) -> Result<Vec<HaEntityState>, ContractError> {
    check_connector_action(store, cfg, scope, false, false, None)?;
    let url = resolve_url(&cfg.base_url, "api/states");
    validate_allowed_url(&url, &cfg.allowed_hosts)?;

    let client = build_client(cfg.timeout_ms)?;
    let mut req = client.get(&url);
    if let Some(tok) = &cfg.auth_token {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .map_err(|e| ContractError::Storage(format!("home_assistant GET '{url}': {e}")))?;
    let raw = read_bounded_text(resp, cfg.max_response_bytes)?;
    let states: Vec<HaEntityState> =
        serde_json::from_str(&raw).map_err(|e| ContractError::Serialization(e.to_string()))?;
    store.record_connector_health(
        &cfg.connector_id,
        &format!("ok:ha_states:{}", states.len()),
        now_ms,
    )?;
    Ok(states)
}

pub fn call_service(
    store: &mut DurableStore,
    cfg: &ConnectorHttpConfig,
    scope: &str,
    domain: &str,
    service: &str,
    payload: &serde_json::Value,
    explicit_approval_ref: Option<&str>,
    now_ms: i64,
) -> Result<serde_json::Value, ContractError> {
    check_connector_action(store, cfg, scope, true, true, explicit_approval_ref)?;
    let url = resolve_url(&cfg.base_url, &format!("api/services/{domain}/{service}"));
    validate_allowed_url(&url, &cfg.allowed_hosts)?;

    let client = build_client(cfg.timeout_ms)?;
    let mut req = client.post(&url).json(payload);
    if let Some(tok) = &cfg.auth_token {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .map_err(|e| ContractError::Storage(format!("home_assistant POST '{url}': {e}")))?;
    let raw = read_bounded_text(resp, cfg.max_response_bytes)?;
    let val: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| ContractError::Serialization(e.to_string()))?;
    store.record_connector_health(
        &cfg.connector_id,
        &format!("ok:ha_service:{domain}.{service}"),
        now_ms,
    )?;
    Ok(val)
}
