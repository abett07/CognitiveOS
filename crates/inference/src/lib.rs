//! Isolated local inference adapters, `models.lock` verification, and bounded schema repair (§6, §18.1).

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use cognitive_contracts::{ContractError, NoteCategory, NoteClassificationOutput};
use serde::{Deserialize, Serialize};

mod strata;
pub use strata::{STRATA_COMPLETION_TOKENS, STRATA_CONTEXT_TOKENS, STRATA_MAX_NOTE_BYTES};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelLockFile {
    pub schema_version: u32,
    pub checked_date: String,
    pub models: Vec<ModelLockEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelLockEntry {
    pub id: String,
    pub tier: String,
    pub target_node: String,
    pub repository: String,
    pub revision: String,
    pub filename: String,
    pub format: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub license: String,
    pub required_runtime: String,
    pub default_context_tokens: u32,
    pub status: String,
}

impl ModelLockFile {
    pub fn parse_toml(raw: &str) -> Result<Self, ContractError> {
        toml::from_str(raw).map_err(|e| ContractError::Serialization(format!("models.lock: {e}")))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TokenUsage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
}

impl TokenUsage {
    pub fn total(self) -> u32 {
        self.prompt_tokens.saturating_add(self.completion_tokens)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedClassification {
    pub output: NoteClassificationOutput,
    pub backend_id: String,
    pub is_test_fake: bool,
    pub attempts_used: u32,
    pub elapsed_micros: u128,
    pub token_usage: TokenUsage,
}

pub struct SourcedCompletion {
    pub text: String,
    pub usage: TokenUsage,
    pub backend_id: String,
    pub is_test_fake: bool,
}

pub trait InferenceBackend: Send + Sync {
    fn backend_id(&self) -> &str;
    fn is_test_fake(&self) -> bool;
    fn health_check(&self) -> Result<(), ContractError>;
    fn complete_structured_note(
        &self,
        note_text: &str,
        repair_hint: Option<&str>,
    ) -> Result<String, ContractError>;

    fn complete_with_source(&self, note: &str, repair: Option<&str>) -> Result<SourcedCompletion, ContractError> {
        let (text, usage) = self.complete_structured_note_with_usage(note, repair)?;
        Ok(SourcedCompletion {
            text, usage, backend_id: self.backend_id().to_owned(), is_test_fake: self.is_test_fake(),
        })
    }

    /// Returns the raw completion text plus observed or deterministically estimated token usage.
    fn complete_structured_note_with_usage(
        &self,
        note_text: &str,
        repair_hint: Option<&str>,
    ) -> Result<(String, TokenUsage), ContractError> {
        let raw = self.complete_structured_note(note_text, repair_hint)?;
        let prompt_bytes = note_text.len() + repair_hint.map_or(0, str::len);
        let usage = TokenUsage {
            prompt_tokens: ((prompt_bytes / 4) as u32).max(1),
            completion_tokens: ((raw.len() / 4) as u32).max(1),
        };
        Ok((raw, usage))
    }

    /// Free-form chat completion over `(role, content)` history (Phase 1
    /// slice B). The default fails closed: backends that only classify
    /// (notably `NoLlmInferenceBackend`) cannot be mistaken for a chat
    /// model, so a worker that needs a reply fails the task honestly
    /// instead of fabricating one. `LocalHttpLlamaBackend` implements this
    /// with its loopback chat endpoint; the labeled fixture answers
    /// deterministically for tests.
    fn complete_chat(
        &self,
        history: &[(String, String)],
    ) -> Result<(String, TokenUsage), ContractError> {
        let _ = history;
        Err(ContractError::PolicyDenied {
            reason: "chat completion is not supported by this inference backend".into(),
        })
    }
}

/// Validates model output against the closed `NoteClassificationOutput` contract (`deny_unknown_fields`),
/// permitting at most `max_repair_attempts` (default 1 per §18.1) before failing closed.
pub fn classify_note_bounded(
    backend: &dyn InferenceBackend,
    note_text: &str,
    max_repair_attempts: u32,
) -> Result<ValidatedClassification, ContractError> {
    let start = Instant::now();
    let max_total = 1 + max_repair_attempts.min(1);
    let mut last_err = String::new();
    let mut total_usage = TokenUsage::default();

    for attempt in 1..=max_total {
        let hint = if attempt == 1 {
            None
        } else {
            Some(last_err.as_str())
        };
        let completion = backend.complete_with_source(note_text, hint)?;
        let attempt_usage = completion.usage;
        total_usage.prompt_tokens = total_usage
            .prompt_tokens
            .saturating_add(attempt_usage.prompt_tokens);
        total_usage.completion_tokens = total_usage
            .completion_tokens
            .saturating_add(attempt_usage.completion_tokens);
        match serde_json::from_str::<NoteClassificationOutput>(completion.text.trim()) {
            Ok(parsed) => {
                return Ok(ValidatedClassification {
                    output: parsed,
                    backend_id: completion.backend_id,
                    is_test_fake: completion.is_test_fake,
                    attempts_used: attempt,
                    elapsed_micros: start.elapsed().as_micros(),
                    token_usage: total_usage,
                });
            }
            Err(err) => {
                last_err = format!("schema validation rejected output: {err}");
            }
        }
    }

    Err(ContractError::MalformedInference {
        attempts: max_total,
        reason: last_err,
    })
}

/// Real local HTTP adapter for `llama-server` / PrismML `llama.cpp` bound strictly to loopback (§6).
pub struct LocalHttpLlamaBackend {
    backend_name: String,
    endpoint: String,
    model_id: String,
    max_tokens: u32,
    system_prompt_override: Option<String>,
    client: reqwest::blocking::Client,
    strata: Option<strata::Profile>,
}

impl LocalHttpLlamaBackend {
    pub fn new_loopback(
        endpoint: String,
        model_id: String,
        max_tokens: u32,
        timeout: Duration,
    ) -> Result<Self, ContractError> {
        if !is_loopback_http_url(&endpoint) {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "unauthenticated non-loopback inference endpoint '{}' rejected",
                    endpoint
                ),
            });
        }
        let client = reqwest::blocking::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|e| ContractError::Storage(format!("init http client: {e}")))?;

        Ok(Self {
            backend_name: format!("llama_http:{model_id}"),
            endpoint,
            model_id,
            max_tokens,
            system_prompt_override: None,
            client,
            strata: None,
        })
    }

    /// Attaches an owner-promoted, exact-digest-verified system prompt (`DI1`/`DI2`) so the
    /// production inference adapter sends it on every call and stamps provenance in `backend_id`.
    pub fn with_system_prompt(mut self, prompt: String, prompt_trace_tag: &str) -> Self {
        self.system_prompt_override = Some(prompt);
        self.backend_name = format!("llama_http:{}|{prompt_trace_tag}", self.model_id);
        self
    }

    /// Free-form chat completion for browser thread replies (DOT-QA-005, `UI-01`).
    /// Unlike the classification path this sends no JSON-schema constraint: the
    /// model answers in prose. `history` is `(role, content)` pairs (`system`,
    /// `owner`/`user`, `assistant`); roles are normalised to the chat API's
    /// `system`/`user`/`assistant`. An empty or whitespace-only reply is an
    /// error so callers never persist a fabricated-looking blank model message.
    pub fn complete_chat(
        &self,
        history: &[(String, String)],
    ) -> Result<(String, TokenUsage), ContractError> {
        if self.strata.is_some() {
            return Err(strata::denied("Strata supports only metered note classification"));
        }
        if history.is_empty() {
            return Err(ContractError::InvalidState(
                "chat completion requires at least one message".into(),
            ));
        }
        let messages: Vec<serde_json::Value> = history
            .iter()
            .map(|(role, content)| {
                let api_role = match role.as_str() {
                    "assistant" => "assistant",
                    "system" => "system",
                    _ => "user",
                };
                serde_json::json!({ "role": api_role, "content": content })
            })
            .collect();
        let prompt_chars: usize = history.iter().map(|(_, c)| c.len()).sum();
        let payload = serde_json::json!({
            "model": self.model_id,
            "temperature": 0.0,
            "max_tokens": self.max_tokens,
            "chat_template_kwargs": { "enable_thinking": false },
            "messages": messages,
        });
        let resp: serde_json::Value = self
            .client
            .post(&self.endpoint)
            .json(&payload)
            .send()
            .map_err(|e| ContractError::Storage(format!("llama-server request failed: {e}")))?
            .error_for_status()
            .map_err(|e| ContractError::Storage(format!("llama-server HTTP error: {e}")))?
            .json()
            .map_err(|e| ContractError::Serialization(format!("llama-server JSON decode: {e}")))?;
        let content = resp
            .pointer("/choices/0/message/content")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .map(ToOwned::to_owned)
            .ok_or_else(|| {
                ContractError::Serialization(
                    "missing /choices/0/message/content in llama-server response".to_string(),
                )
            })?;
        if content.is_empty() {
            return Err(ContractError::MalformedInference {
                attempts: 1,
                reason: "llama-server returned an empty chat reply".into(),
            });
        }
        let prompt_tokens = resp
            .pointer("/usage/prompt_tokens")
            .and_then(|v| v.as_u64())
            .map(|n| n.min(u32::MAX as u64) as u32)
            .unwrap_or_else(|| ((prompt_chars / 4) as u32).max(1));
        let completion_tokens = resp
            .pointer("/usage/completion_tokens")
            .and_then(|v| v.as_u64())
            .map(|n| n.min(u32::MAX as u64) as u32)
            .unwrap_or_else(|| ((content.len() / 4) as u32).max(1));
        Ok((
            content,
            TokenUsage { prompt_tokens, completion_tokens },
        ))
    }
}

fn is_loopback_http_url(url: &str) -> bool {
    url.starts_with("http://127.0.0.1:")
        || url.starts_with("http://localhost:")
        || url.starts_with("http://[::1]:")
}

/// Validates that an inference endpoint is a loopback-only HTTP URL, without
/// constructing any HTTP client. Safe to call inside an async context: building
/// a `reqwest::blocking` client there panics on drop, so startup validation
/// must not construct one (DOT-QA-005).
pub fn validate_loopback_http_url(url: &str) -> Result<(), ContractError> {
    if is_loopback_http_url(url) {
        Ok(())
    } else {
        Err(ContractError::PolicyDenied {
            reason: format!(
                "unauthenticated non-loopback inference endpoint '{url}' rejected"
            ),
        })
    }
}

impl InferenceBackend for LocalHttpLlamaBackend {
    fn backend_id(&self) -> &str {
        &self.backend_name
    }

    fn is_test_fake(&self) -> bool {
        false
    }

    fn health_check(&self) -> Result<(), ContractError> {
        if let Some(profile) = &self.strata {
            return self.check_strata_ready(profile, Instant::now() + profile.timeout);
        }
        let base = self
            .endpoint
            .split("/v1/")
            .next()
            .unwrap_or(&self.endpoint);
        let health_url = format!("{base}/health");
        let resp = self
            .client
            .get(&health_url)
            .send()
            .map_err(|e| ContractError::Storage(format!("inference health check failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(ContractError::Storage(format!(
                "inference health returned HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    fn complete_chat(
        &self,
        history: &[(String, String)],
    ) -> Result<(String, TokenUsage), ContractError> {
        // Calls the inherent `LocalHttpLlamaBackend::complete_chat` (the
        // DOT-QA-005 loopback chat path): inherent methods take precedence
        // over this trait method in resolution, so this is not recursion.
        self.complete_chat(history)
    }

    fn complete_structured_note(
        &self,
        note_text: &str,
        repair_hint: Option<&str>,
    ) -> Result<String, ContractError> {
        self.complete_structured_note_with_usage(note_text, repair_hint)
            .map(|(text, _)| text)
    }

    fn complete_structured_note_with_usage(
        &self,
        note_text: &str,
        repair_hint: Option<&str>,
    ) -> Result<(String, TokenUsage), ContractError> {
        if self.strata.is_some() {
            return Err(strata::denied("Strata requires a local budget reservation before generation"));
        }
        let payload = self.note_payload(note_text, repair_hint);
        let resp: serde_json::Value = self
            .client
            .post(&self.endpoint)
            .json(&payload)
            .send()
            .map_err(|e| ContractError::Storage(format!("llama-server request failed: {e}")))?
            .error_for_status()
            .map_err(|e| ContractError::Storage(format!("llama-server HTTP error: {e}")))?
            .json()
            .map_err(|e| ContractError::Serialization(format!("llama-server JSON decode: {e}")))?;

        let content = resp
            .pointer("/choices/0/message/content")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned)
            .ok_or_else(|| {
                ContractError::Serialization(
                    "missing /choices/0/message/content in llama-server response".to_string(),
                )
            })?;

        let prompt_tokens = resp
            .pointer("/usage/prompt_tokens")
            .and_then(|v| v.as_u64())
            .map(|n| n.min(u32::MAX as u64) as u32)
            .unwrap_or_else(|| ((note_text.len() / 4) as u32).max(1));
        let completion_tokens = resp
            .pointer("/usage/completion_tokens")
            .and_then(|v| v.as_u64())
            .map(|n| n.min(u32::MAX as u64) as u32)
            .unwrap_or_else(|| ((content.len() / 4) as u32).max(1));

        Ok((content, TokenUsage { prompt_tokens, completion_tokens }))
    }
}

impl LocalHttpLlamaBackend {
    fn note_payload(&self, note_text: &str, repair_hint: Option<&str>) -> serde_json::Value {
        let mut system_prompt = self.system_prompt_override.clone().unwrap_or_else(|| {
            String::from(
                "Classify the user note into exactly one JSON object matching \
                 {\"category\":\"project\"|\"reminder\"|\"other\"} with no extra keys.",
            )
        });
        if let Some(hint) = repair_hint {
            system_prompt.push_str(" Previous output failed validation (");
            system_prompt.push_str(hint);
            system_prompt.push_str("). Output ONLY valid JSON with key 'category'.");
        }

        // Reasoning-capable models (e.g. Bonsai 2 / Qwen-family templates) otherwise spend the
        // completion budget in `reasoning_content` and return empty `content` (observed T-007).
        // Disable template thinking and grammar-constrain output to the closed schema.
        serde_json::json!({
            "model": self.model_id,
            "temperature": 0.0,
            "max_tokens": self.max_tokens,
            "chat_template_kwargs": { "enable_thinking": false },
            "response_format": {
                "type": "json_schema",
                "json_schema": {
                    "name": "note_classification",
                    "strict": true,
                    "schema": {
                        "type": "object",
                        "properties": {
                            "category": {
                                "type": "string",
                                "enum": ["project", "reminder", "other"]
                            }
                        },
                        "required": ["category"],
                        "additionalProperties": false
                    }
                }
            },
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": note_text }
            ]
        })
    }
}
/// Reports `is_test_fake() == true` so production policy rejects it unless explicitly opted in.
pub struct LabeledFixtureClassifierBackend {
    scripted_raw_responses: Mutex<VecDeque<String>>,
    scripted_chat_responses: Mutex<VecDeque<String>>,
}

impl LabeledFixtureClassifierBackend {
    pub fn new_deterministic() -> Self {
        Self {
            scripted_raw_responses: Mutex::new(VecDeque::new()),
            scripted_chat_responses: Mutex::new(VecDeque::new()),
        }
    }

    pub fn with_scripted_responses<I, S>(responses: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            scripted_raw_responses: Mutex::new(responses.into_iter().map(Into::into).collect()),
            scripted_chat_responses: Mutex::new(VecDeque::new()),
        }
    }

    /// Fixture with scripted free-form chat replies (Phase 1 slice B).
    /// Replies are consumed in order by `complete_chat`; when the queue is
    /// empty the backend falls back to a deterministic `test_fake` reply
    /// derived from the last user message, never a real model call.
    pub fn with_scripted_chat_responses<I, S>(responses: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            scripted_raw_responses: Mutex::new(VecDeque::new()),
            scripted_chat_responses: Mutex::new(responses.into_iter().map(Into::into).collect()),
        }
    }
}

impl InferenceBackend for LabeledFixtureClassifierBackend {
    fn backend_id(&self) -> &str {
        "test_fake:deterministic_fixture_v1"
    }

    fn is_test_fake(&self) -> bool {
        true
    }

    fn health_check(&self) -> Result<(), ContractError> {
        Ok(())
    }

    fn complete_chat(
        &self,
        history: &[(String, String)],
    ) -> Result<(String, TokenUsage), ContractError> {
        if history.is_empty() {
            return Err(ContractError::InvalidState(
                "chat completion requires at least one message".into(),
            ));
        }
        if let Some(scripted) = self
            .scripted_chat_responses
            .lock()
            .expect("scripted mutex")
            .pop_front()
        {
            let usage = TokenUsage {
                prompt_tokens: ((history.iter().map(|(_, c)| c.len()).sum::<usize>() / 4) as u32)
                    .max(1),
                completion_tokens: ((scripted.len() / 4) as u32).max(1),
            };
            return Ok((scripted, usage));
        }
        // Deterministic fallback, clearly labeled as a test fake: echoes the
        // last user message so tests can assert the reply path end to end
        // without scripting every reply.
        let last_user = history
            .iter()
            .rev()
            .find(|(role, _)| role != "assistant" && role != "system")
            .map(|(_, content)| content.as_str())
            .unwrap_or("");
        let mut short: String = last_user.chars().take(200).collect();
        if last_user.chars().count() > 200 {
            short.push('…');
        }
        let reply = format!("test_fake chat reply to: {short}");
        let usage = TokenUsage {
            prompt_tokens: ((history.iter().map(|(_, c)| c.len()).sum::<usize>() / 4) as u32)
                .max(1),
            completion_tokens: ((reply.len() / 4) as u32).max(1),
        };
        Ok((reply, usage))
    }

    fn complete_structured_note(
        &self,
        note_text: &str,
        _repair_hint: Option<&str>,
    ) -> Result<String, ContractError> {
        if let Some(scripted) = self
            .scripted_raw_responses
            .lock()
            .expect("scripted mutex")
            .pop_front()
        {
            return Ok(scripted);
        }

        let lower = note_text.to_ascii_lowercase();
        let category = if lower.contains("milestone")
            || lower.contains("project")
            || lower.contains("sqlite")
        {
            NoteCategory::Project
        } else if lower.contains("remind") || lower.contains("tomorrow") {
            NoteCategory::Reminder
        } else {
            NoteCategory::Other
        };

        serde_json::to_string(&NoteClassificationOutput { category })
            .map_err(|e| ContractError::Serialization(e.to_string()))
    }
}

/// Hybrid inference backend that tries `primary` first (e.g., 27B GPU server) and
/// automatically fails over to `fallback` (e.g., resident 0-VRAM 4B CPU server) on any error.
pub struct FailoverInferenceBackend {
    primary: Box<dyn InferenceBackend>,
    fallback: Box<dyn InferenceBackend>,
}

impl FailoverInferenceBackend {
    pub fn new(primary: Box<dyn InferenceBackend>, fallback: Box<dyn InferenceBackend>) -> Self {
        Self { primary, fallback }
    }

    pub fn fallback_backend_id(&self) -> &str {
        self.fallback.backend_id()
    }
}

impl InferenceBackend for FailoverInferenceBackend {
    fn backend_id(&self) -> &str {
        self.primary.backend_id()
    }

    fn is_test_fake(&self) -> bool {
        self.primary.is_test_fake() && self.fallback.is_test_fake()
    }

    fn health_check(&self) -> Result<(), ContractError> {
        self.primary
            .health_check()
            .or_else(|_| self.fallback.health_check())
    }

    fn complete_chat(
        &self,
        history: &[(String, String)],
    ) -> Result<(String, TokenUsage), ContractError> {
        match self.primary.complete_chat(history) {
            Ok(ok) => Ok(ok),
            Err(primary_err) => {
                eprintln!(
                    "{{\"event\":\"inference_failover_chat\",\"primary\":\"{}\",\"fallback\":\"{}\",\"error\":\"{}\"}}",
                    self.primary.backend_id(),
                    self.fallback.backend_id(),
                    primary_err
                );
                self.fallback.complete_chat(history).map_err(|fallback_err| {
                    ContractError::Storage(format!(
                        "primary '{}' failed ({primary_err}); fallback '{}' failed ({fallback_err})",
                        self.primary.backend_id(),
                        self.fallback.backend_id()
                    ))
                })
            }
        }
    }

    fn complete_structured_note(
        &self,
        note_text: &str,
        repair_hint: Option<&str>,
    ) -> Result<String, ContractError> {
        self.complete_structured_note_with_usage(note_text, repair_hint)
            .map(|(text, _)| text)
    }

    fn complete_structured_note_with_usage(
        &self,
        note_text: &str,
        repair_hint: Option<&str>,
    ) -> Result<(String, TokenUsage), ContractError> {
        self.complete_with_source(note_text, repair_hint).map(|r| (r.text, r.usage))
    }

    fn complete_with_source(&self, note_text: &str, repair_hint: Option<&str>) -> Result<SourcedCompletion, ContractError> {
        match self
            .primary
            .complete_with_source(note_text, repair_hint)
        {
            Ok(ok) => Ok(ok),
            Err(primary_err) => {
                eprintln!(
                    "{{\"event\":\"inference_failover\",\"primary\":\"{}\",\"fallback\":\"{}\",\"error\":\"{}\"}}",
                    self.primary.backend_id(),
                    self.fallback.backend_id(),
                    primary_err
                );
                self.fallback
                    .complete_with_source(note_text, repair_hint)
                    .map_err(|fallback_err| {
                        ContractError::Storage(format!(
                            "primary '{}' failed ({primary_err}); fallback '{}' failed ({fallback_err})",
                            self.primary.backend_id(),
                            self.fallback.backend_id()
                        ))
                    })
            }
        }
    }
}

/// Explicit `no_llm` operational mode backend (`MA6`, `§13`, `§25`).
/// Guarantees zero LLM calls, zero hidden cloud fallbacks, and typed fail-closed refusal
/// whenever a task attempts to invoke neural inference while LLM-free mode is active.
#[derive(Debug, Clone, Default)]
pub struct NoLlmInferenceBackend;

impl InferenceBackend for NoLlmInferenceBackend {
    fn backend_id(&self) -> &str {
        "no_llm_mode"
    }

    fn is_test_fake(&self) -> bool {
        false
    }

    fn health_check(&self) -> Result<(), ContractError> {
        Err(ContractError::PolicyDenied {
            reason: "no_llm_mode_active: neural inference intentionally disabled".into(),
        })
    }

    fn complete_chat(
        &self,
        _history: &[(String, String)],
    ) -> Result<(String, TokenUsage), ContractError> {
        Err(ContractError::PolicyDenied {
            reason: "no_llm_mode_active: chat reply requires unavailable neural inference".into(),
        })
    }

    fn complete_structured_note(
        &self,
        _note_text: &str,
        _repair_hint: Option<&str>,
    ) -> Result<String, ContractError> {
        Err(ContractError::PolicyDenied {
            reason: "no_llm_mode_active: task requires unavailable semantic LLM inference".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history() -> Vec<(String, String)> {
        vec![
            ("system".to_string(), "You are a test assistant.".to_string()),
            ("owner".to_string(), "What is my dog called?".to_string()),
        ]
    }

    #[test]
    fn fixture_chat_returns_scripted_then_deterministic_reply() {
        let backend = LabeledFixtureClassifierBackend::with_scripted_chat_responses([
            "Biscuit, per local memory.",
        ]);
        let (text, usage) = backend.complete_chat(&history()).unwrap();
        assert_eq!(text, "Biscuit, per local memory.");
        assert!(usage.completion_tokens > 0);
        // Queue exhausted: deterministic labeled fallback, no model call.
        let (fallback, _) = backend.complete_chat(&history()).unwrap();
        assert!(fallback.starts_with("test_fake chat reply to: "));
        assert!(fallback.contains("What is my dog called?"));
        assert!(backend.is_test_fake());
    }

    #[test]
    fn fixture_chat_rejects_empty_history() {
        let backend = LabeledFixtureClassifierBackend::new_deterministic();
        assert!(backend.complete_chat(&[]).is_err());
    }

    #[test]
    fn no_llm_chat_fails_closed_with_named_reason() {
        let backend = NoLlmInferenceBackend;
        let err = backend.complete_chat(&history()).unwrap_err();
        assert!(err.to_string().contains("no_llm_mode_active"), "{err}");
    }
}
