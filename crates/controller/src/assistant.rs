//! Opt-in controller-local inference consumer for the Assistant vertical slice.
use std::{net::IpAddr, time::Duration};

use anyhow::{bail, Context, Result};
use cognitive_api::ApiServerState;
use cognitive_memory::assistant::{AssistantClaim, MAX_ASSISTANT_REPLY_BYTES};
use reqwest::{Client, Url};
use serde_json::{json, Value};

const SYSTEM: &str = "You are the user's private local CognitiveOS assistant. Answer clearly and honestly. Do not claim to have called tools, browsed, or carried out actions; this surface only produces conversation.";

pub struct LocalAssistant {
    endpoint: Url,
    model: String,
    client: Client,
}

impl LocalAssistant {
    pub fn new(endpoint: &str, model: &str) -> Result<Self> {
        let endpoint = Url::parse(endpoint).context("invalid Assistant endpoint")?;
        if endpoint.scheme() != "http"
            || endpoint.host_str().and_then(|host| host.trim_matches(['[', ']']).parse::<IpAddr>().ok()).is_none_or(|ip| !ip.is_loopback())
            || !endpoint.username().is_empty() || endpoint.password().is_some()
            || endpoint.query().is_some() || endpoint.fragment().is_some()
            || endpoint.path() != "/v1/chat/completions"
        {
            bail!("Assistant requires a numeric loopback HTTP /v1/chat/completions endpoint");
        }
        if model.is_empty() || model.len()>160 || model.chars().any(char::is_control) {
            bail!("Assistant model ID is empty or invalid");
        }
        let client = Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3)).timeout(Duration::from_secs(65)).build()?;
        Ok(Self {endpoint,model:model.to_owned(),client})
    }

    async fn reply(&self, claim: &AssistantClaim) -> Result<String> {
        let mut messages=vec![json!({"role":"system","content":SYSTEM})];
        messages.extend(claim.messages.iter().map(|m|json!({"role":m.role,"content":m.content})));
        let mut response=self.client.post(self.endpoint.clone())
            .json(&json!({"model":self.model,"messages":messages,"temperature":0.2,"max_tokens":384,"stream":false}))
            .send().await?.error_for_status()?;
        let mut body=Vec::new();
        while let Some(chunk)=response.chunk().await? {
            if body.len()+chunk.len()>65536 { bail!("Assistant response exceeds transport bound"); }
            body.extend_from_slice(&chunk);
        }
        let decoded: Value=serde_json::from_slice(&body)?;
        if decoded["model"].as_str() != Some(self.model.as_str()) {
            bail!("Assistant endpoint did not confirm the selected model");
        }
        let message=&decoded["choices"][0]["message"];
        if message["role"] != "assistant" || !message["tool_calls"].is_null() || !message["function_call"].is_null()
            || decoded["choices"][0]["finish_reason"] == "length" {
            bail!("Assistant response did not contain a complete plain reply");
        }
        let reply=message["content"].as_str().context("Assistant response lacks plain text")?.trim();
        if reply.is_empty() || reply.len()>MAX_ASSISTANT_REPLY_BYTES {
            bail!("Assistant text is empty or exceeds the allowed size");
        }
        Ok(reply.to_owned())
    }

    pub async fn run(self, state: ApiServerState) {
        let mut interval=tokio::time::interval(Duration::from_millis(500));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let host=state.controller.clone();
            let claim=match tokio::task::spawn_blocking(move || host.lock().expect("controller mutex")
                .claim_assistant_turn(super::now_unix_ms())).await {
                Ok(Ok(Some(claim))) => claim,
                Ok(Ok(None)) => continue,
                _ => {tracing::warn!("Assistant could not claim a conversation turn"); continue;}
            };
            // Do not log user messages, provider bodies, or transport diagnostics.
            let reply=self.reply(&claim).await.ok();
            let model=self.model.clone();
            let host=state.controller.clone();
            if !matches!(tokio::task::spawn_blocking(move || host.lock().expect("controller mutex")
                .finish_assistant_turn(&claim,reply.as_deref().map(|r|(r,model.as_str())),super::now_unix_ms())).await, Ok(Ok(_))) {
                tracing::warn!("Assistant could not persist the conversation result");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_numeric_loopback_can_be_configured() {
        assert!(LocalAssistant::new("http://127.0.0.1:14400/v1/chat/completions","model").is_ok());
        assert!(LocalAssistant::new("http://[::1]:14400/v1/chat/completions","model").is_ok());
        assert!(LocalAssistant::new("https://example.invalid/v1/chat/completions","model").is_err());
        assert!(LocalAssistant::new("http://127.0.0.1/v1/chat/completions?x=1","model").is_err());
    }
}
