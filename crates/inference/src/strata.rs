use std::io::Read;
use std::time::{Duration, Instant};

use reqwest::{blocking::RequestBuilder, redirect, StatusCode, Url};
use serde_json::Value;

use super::{ContractError, LocalHttpLlamaBackend, TokenUsage};

pub const STRATA_CONTEXT_TOKENS: u32 = 8192;
pub const STRATA_COMPLETION_TOKENS: u32 = 128;
pub const STRATA_MAX_NOTE_BYTES: usize = 4096;
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
const CHAT_PATH: &str = "/v1/chat/completions";

pub(super) struct Profile {
    origin: Url,
    pub(super) timeout: Duration,
}

pub(super) fn denied(reason: &str) -> ContractError {
    ContractError::PolicyDenied { reason: reason.into() }
}

fn strata_origin(endpoint: &str) -> Result<Url, ContractError> {
    let invalid = || denied("Strata requires an exact HTTP completion URL with a literal loopback address and explicit port");
    let authority = endpoint
        .strip_prefix("http://")
        .and_then(|s| s.strip_suffix(CHAT_PATH))
        .ok_or_else(invalid)?;
    let port = authority
        .strip_prefix("127.0.0.1:")
        .or_else(|| authority.strip_prefix("[::1]:"))
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|port| *port > 0)
        .ok_or_else(invalid)?;
    let mut url = Url::parse(endpoint).map_err(|_| invalid())?;
    if url.path() != CHAT_PATH
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.port_or_known_default() != Some(port)
    {
        return Err(invalid());
    }
    url.set_path("/");
    Ok(url)
}

impl LocalHttpLlamaBackend {
    pub fn new_strata_loopback(
        endpoint: String,
        model_id: String,
        timeout: Duration,
    ) -> Result<Self, ContractError> {
        let origin = strata_origin(&endpoint)?;
        if model_id.is_empty()
            || model_id.len() > 128
            || !model_id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return Err(denied("Strata requires a valid expected loaded model ID"));
        }
        let timeout = timeout.clamp(Duration::from_secs(1), Duration::from_secs(10));
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(timeout)
            .build()
            .map_err(|_| ContractError::Storage("initializing Strata HTTP client failed".into()))?;

        Ok(Self {
            backend_name: format!("strata_http:{model_id}"),
            endpoint,
            model_id,
            max_tokens: STRATA_COMPLETION_TOKENS,
            system_prompt_override: None,
            client,
            strata: Some(Profile { origin, timeout }),
        })
    }

    pub(super) fn check_strata_ready(
        &self,
        profile: &Profile,
        deadline: Instant,
    ) -> Result<(), ContractError> {
        let get = |path| {
            let mut url = profile.origin.clone();
            url.set_path(path);
            read_json(self.client.get(url), deadline)
        };
        let health = get("/health")?;
        if health["service"].as_str() != Some("strata")
            || health["status"].as_str() != Some("ok")
            || health["loaded"].as_bool() != Some(true)
            || health["model"].as_str() != Some(self.model_id.as_str())
            || health["max_context"].as_u64() != Some(u64::from(STRATA_CONTEXT_TOKENS))
        {
            return Err(denied("Strata health did not confirm a loaded matching model and context"));
        }
        let models = get("/v1/models")?;
        let Some([model]) = models["data"].as_array().map(Vec::as_slice) else {
            return Err(denied("Strata must advertise exactly one loaded model"));
        };
        if model["id"].as_str() != Some(self.model_id.as_str())
            || model["owned_by"].as_str() != Some("strata")
            || model.get("alias_of").is_some()
            || model.pointer("/status/value").and_then(Value::as_str) != Some("loaded")
            || model["context_length"].as_u64() != Some(u64::from(STRATA_CONTEXT_TOKENS))
            || ["/max_model_len", "/max_context_length", "/meta/n_ctx", "/limit/context"]
                .iter()
                .filter_map(|field| model.pointer(field))
                .any(|value| value.as_u64() != Some(u64::from(STRATA_CONTEXT_TOKENS)))
        {
            return Err(denied("Strata loaded model identity or context mismatch"));
        }
        let slots = get("/slots")?;
        let Some([slot]) = slots.as_array().map(Vec::as_slice) else {
            return Err(denied("Strata requires exactly one reported slot"));
        };
        if slot["id"].as_u64() != Some(0)
            || slot["n_ctx"].as_u64() != Some(u64::from(STRATA_CONTEXT_TOKENS))
            || slot["is_processing"].as_bool() != Some(false)
        {
            return Err(denied("Strata slot is busy or reports a mismatched context"));
        }
        Ok(())
    }

    /// Performs one generation after readiness and a successful local budget reservation.
    pub fn complete_strata_note(
        &self,
        note: &str,
        repair: bool,
        deadline: Instant,
        reserve: impl FnOnce(Duration) -> Result<(), ContractError>,
    ) -> Result<(String, TokenUsage), ContractError> {
        let profile = self.strata.as_ref().ok_or_else(|| denied("Strata profile required"))?;
        if note.len() > STRATA_MAX_NOTE_BYTES || self.system_prompt_override.is_some() {
            return Err(denied("Strata requires bounded note input and the built-in prompt"));
        }
        let deadline = deadline.min(Instant::now() + profile.timeout);
        self.check_strata_ready(profile, deadline)?;
        let hint = repair.then_some("the category object did not match the required schema");
        let mut payload = self.note_payload(note, hint);
        payload["reasoning_effort"] = Value::from("none");
        payload["n"] = Value::from(1);
        payload["stream"] = Value::from(false);
        reserve(profile.timeout)?;

        let response = read_json(self.client.post(&self.endpoint).json(&payload), deadline)?;
        parse_completion(&response, &self.model_id)
    }
}

fn read_json(request: RequestBuilder, deadline: Instant) -> Result<Value, ContractError> {
    let timeout = deadline.saturating_duration_since(Instant::now());
    if timeout.is_zero() {
        return Err(ContractError::Storage("Strata request deadline elapsed".into()));
    }
    let response = request
        .timeout(timeout)
        .send()
        .map_err(|_| ContractError::Storage("Strata HTTP request failed or timed out".into()))?;
    if response.status() != StatusCode::OK {
        return Err(ContractError::Storage(format!("Strata returned HTTP {}", response.status())));
    }
    let mut bytes = Vec::new();
    response.take((MAX_RESPONSE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| ContractError::Storage("Strata response read failed or timed out".into()))?;
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(denied("Strata response exceeded the byte limit"));
    }
    if Instant::now() >= deadline {
        return Err(ContractError::Storage("Strata response deadline elapsed".into()));
    }
    serde_json::from_slice(&bytes)
        .map_err(|_| ContractError::Serialization("invalid Strata response JSON".into()))
}

fn parse_completion(response: &Value, model_id: &str) -> Result<(String, TokenUsage), ContractError> {
    let Some([choice]) = response["choices"].as_array().map(Vec::as_slice) else {
        return Err(denied("Strata must return exactly one completion choice"));
    };
    let message = &choice["message"];
    if [response, choice, message].iter().any(|value| {
        ["tool_calls", "function_call", "strata_mcp", "strata_rejected_tool_calls", "strata_unread_tool_markup"]
            .iter()
            .any(|field| value.get(*field).is_some())
    }) {
        return Err(denied("Strata returned an unsolicited tool call or tool markup"));
    }
    if response["model"].as_str() != Some(model_id)
        || response.get("error").is_some()
        || choice["index"].as_u64() != Some(0)
        || choice["finish_reason"].as_str() != Some("stop")
        || message["role"].as_str() != Some("assistant")
        || message.get("refusal").is_some_and(|field| !field.is_null())
    {
        return Err(denied("Strata returned an invalid or unfinished completion"));
    }
    let content = message["content"].as_str()
        .filter(|text| !text.trim().is_empty() && !text.contains('<'))
        .ok_or_else(|| denied("Strata returned empty content or unexpected markup"))?;
    let usage = &response["usage"];
    let token_count = |field: &str, cap: u32| {
        usage[field].as_u64().filter(|n| (1..=u64::from(cap)).contains(n)).map(|n| n as u32)
    };
    let prompt_tokens = token_count("prompt_tokens", STRATA_CONTEXT_TOKENS - STRATA_COMPLETION_TOKENS)
        .ok_or_else(|| denied("Strata prompt usage is missing or exceeds the reservation"))?;
    let completion_tokens = token_count("completion_tokens", STRATA_COMPLETION_TOKENS)
        .ok_or_else(|| denied("Strata completion usage is missing or exceeds the reservation"))?;
    let reasoning_content = message.get("reasoning_content");
    if usage["total_tokens"].as_u64() != Some(u64::from(prompt_tokens + completion_tokens))
        || reasoning_content.is_some_and(|value| value.as_str() != Some("") && !value.is_null())
        || usage.pointer("/completion_tokens_details/reasoning_tokens").is_some_and(|n| n.as_u64() != Some(0))
    {
        return Err(denied("Strata returned inconsistent usage or unexpected reasoning"));
    }
    Ok((content.to_owned(), TokenUsage { prompt_tokens, completion_tokens }))
}
