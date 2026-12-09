//! Optional, opt-in external connector HTTP/protocol adapters (`INT-04/05/07/12`).
//! Every connector must first be explicitly installed and enabled in `DurableStore`,
//! defaults to read-only, restricts outbound URLs to an explicit `allowed_hosts` allowlist,
//! and enforces `evaluate_opt_in_connector_action` for any write or safety-critical request.

pub mod caldav;
pub mod git_forge;
pub mod home_assistant;
pub mod rss;

use std::io::Read;
use std::time::Duration;

use cognitive_cognition::{evaluate_opt_in_connector_action, ConnectorActionCheck};
use cognitive_contracts::ContractError;
use cognitive_memory::compartments::ConnectorView;
use cognitive_memory::DurableStore;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectorHttpConfig {
    pub connector_id: String,
    pub base_url: String,
    pub allowed_hosts: Vec<String>,
    pub auth_token: Option<String>,
    pub timeout_ms: u64,
    pub max_response_bytes: usize,
    pub allow_writes: bool,
}

impl Default for ConnectorHttpConfig {
    fn default() -> Self {
        Self {
            connector_id: String::new(),
            base_url: String::new(),
            allowed_hosts: Vec::new(),
            auth_token: None,
            timeout_ms: 5_000,
            max_response_bytes: 512 * 1024,
            allow_writes: false,
        }
    }
}

pub fn ensure_connector_active(
    store: &DurableStore,
    connector_id: &str,
) -> Result<ConnectorView, ContractError> {
    let view = store.get_connector(connector_id)?;
    if view.revoked || !view.enabled {
        return Err(ContractError::PolicyDenied {
            reason: format!(
                "connector '{}' is not active (enabled={}, revoked={})",
                connector_id, view.enabled, view.revoked
            ),
        });
    }
    Ok(view)
}

pub fn check_connector_action(
    store: &DurableStore,
    cfg: &ConnectorHttpConfig,
    scope: &str,
    write_requested: bool,
    safety_critical: bool,
    explicit_approval_ref: Option<&str>,
) -> Result<ConnectorView, ContractError> {
    let view = ensure_connector_active(store, &cfg.connector_id)?;
    if write_requested && !cfg.allow_writes {
        return Err(ContractError::PolicyDenied {
            reason: format!(
                "connector '{}' is configured read-only (allow_writes=false)",
                cfg.connector_id
            ),
        });
    }
    let scope_refs: Vec<&str> = view.scopes.iter().map(String::as_str).collect();
    let check = ConnectorActionCheck {
        connector_kind: view.kind.clone(),
        scope: scope.to_string(),
        write_requested,
        safety_critical,
        explicit_approval_ref: explicit_approval_ref.map(ToOwned::to_owned),
    };
    evaluate_opt_in_connector_action(&check, &scope_refs)?;
    Ok(view)
}

pub fn validate_allowed_url(url: &str, allowed_hosts: &[String]) -> Result<(), ContractError> {
    let parsed = reqwest::Url::parse(url)
        .map_err(|e| ContractError::InvalidState(format!("invalid url '{url}': {e}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ContractError::PolicyDenied {
            reason: format!("unsupported connector url scheme '{}'", parsed.scheme()),
        });
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| ContractError::InvalidState(format!("url '{url}' missing host")))?;
    let host_port = match parsed.port() {
        Some(p) => format!("{host}:{p}"),
        None => host.to_string(),
    };
    let ok = allowed_hosts
        .iter()
        .any(|allowed| allowed == host || allowed == &host_port);
    if !ok {
        return Err(ContractError::PolicyDenied {
            reason: format!("host '{host}' is not in connector allowed_hosts"),
        });
    }
    Ok(())
}

pub(crate) fn resolve_url(base_url: &str, path_or_url: &str) -> String {
    if path_or_url.starts_with("http://") || path_or_url.starts_with("https://") {
        path_or_url.to_string()
    } else {
        format!(
            "{}/{}",
            base_url.trim_end_matches('/'),
            path_or_url.trim_start_matches('/')
        )
    }
}

pub(crate) fn build_client(timeout_ms: u64) -> Result<Client, ContractError> {
    Client::builder()
        .timeout(Duration::from_millis(timeout_ms.clamp(250, 60_000)))
        .build()
        .map_err(|e| ContractError::Storage(format!("http client init: {e}")))
}

pub(crate) fn read_bounded_text(
    mut resp: reqwest::blocking::Response,
    max_bytes: usize,
) -> Result<String, ContractError> {
    let status = resp.status();
    if !status.is_success() {
        return Err(ContractError::Storage(format!(
            "connector upstream returned HTTP {}",
            status.as_u16()
        )));
    }
    let limit = max_bytes.max(1024);
    let mut buf = Vec::new();
    let mut handle = (&mut resp).take((limit + 1) as u64);
    handle
        .read_to_end(&mut buf)
        .map_err(|e| ContractError::Storage(format!("read connector response: {e}")))?;
    if buf.len() > limit {
        return Err(ContractError::PolicyDenied {
            reason: format!("connector response exceeded max_response_bytes ({limit})"),
        });
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}
