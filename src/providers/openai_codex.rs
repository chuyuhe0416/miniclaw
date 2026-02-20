//! OpenAI Codex provider (ChatGPT backend-api codex/responses)
//!
//! Uses OAuth access token obtained via OpenAI Codex OAuth flow.

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use futures::{Stream, StreamExt};
use serde_json::Value;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::{usage_from_headers, CompletionRequest, CompletionResponse, Message, Provider, Role, StopReason, StreamChunk};
use crate::oauth::refresh_openai_codex_token;
use base64::Engine;

const CODEX_URL: &str = "https://chatgpt.com/backend-api/codex/responses";
const JWT_CLAIM_PATH: &str = "https://api.openai.com/auth";

#[derive(Debug, Clone, Default)]
struct TokenState {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_at: Option<i64>,
}

#[derive(Clone)]
pub struct OpenAICodexProvider {
    state: Arc<RwLock<TokenState>>,
    client: reqwest::Client,
}

impl OpenAICodexProvider {
    pub fn new(access_token: Option<String>, refresh_token: Option<String>, expires_at: Option<i64>) -> Self {
        Self {
            state: Arc::new(RwLock::new(TokenState { access_token, refresh_token, expires_at })),
            client: reqwest::Client::new(),
        }
    }

    fn model_id(model: &str) -> &str {
        model.split_once('/').map(|(_, m)| m).unwrap_or(model)
    }

    fn now_ms() -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    fn needs_refresh(expires_at: Option<i64>) -> bool {
        let Some(exp) = expires_at else { return false };
        // refresh if expiring within 2 minutes
        Self::now_ms() + 2 * 60 * 1000 >= exp
    }

    async fn ensure_token(&self) -> Result<String> {
        // Fast path: have access token and not expiring
        {
            let s = self.state.read().await;
            if let Some(tok) = &s.access_token {
                if !Self::needs_refresh(s.expires_at) {
                    return Ok(tok.clone());
                }
            }
        }

        // Refresh if possible
        let refresh_token = { self.state.read().await.refresh_token.clone() };
        if let Some(refresh) = refresh_token {
            let t = refresh_openai_codex_token(&refresh).await.context("refresh openai codex token")?;
            let mut s = self.state.write().await;
            s.access_token = Some(t.access_token.clone());
            s.refresh_token = Some(t.refresh_token);
            s.expires_at = Some(t.expires_at);
            return Ok(t.access_token);
        }

        Err(anyhow!("OpenAI Codex OAuth token missing. Run `miniclaw init` and enable OpenAI Codex OAuth."))
    }

    fn extract_account_id(jwt: &str) -> Result<String> {
        let parts: Vec<&str> = jwt.split('.').collect();
        if parts.len() != 3 {
            return Err(anyhow!("Invalid JWT"));
        }
        let payload_b64 = parts[1];
        let payload_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(payload_b64)
            .context("decode jwt payload")?;
        let payload: Value = serde_json::from_slice(&payload_bytes).context("parse jwt payload")?;
        let account_id = payload
            .get(JWT_CLAIM_PATH)
            .and_then(|v| v.get("chatgpt_account_id"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("JWT missing chatgpt_account_id"))?;
        Ok(account_id.to_string())
    }

    fn build_instructions(messages: &[Message]) -> Option<String> {
        let sys: Vec<String> = messages
            .iter()
            .filter(|m| m.role == Role::System)
            .map(|m| m.content.clone())
            .filter(|s| !s.trim().is_empty())
            .collect();
        if sys.is_empty() { None } else { Some(sys.join("\n\n")) }
    }

    fn build_input(messages: &[Message]) -> Vec<Value> {
        let mut out = Vec::new();
        for m in messages {
            if m.role == Role::System {
                continue;
            }
            
            let (role_str, type_str) = match m.role {
                Role::User => ("user", "input_text"),
                Role::Assistant => ("assistant", "output_text"),
                Role::System => continue,
            };

            out.push(serde_json::json!({
                "role": role_str,
                "content": [{"type": type_str, "text": m.content}]
            }));
        }
        out
    }

    async fn call_codex(&self, request: CompletionRequest) -> Result<CompletionResponse> {
        let token = self.ensure_token().await?;
        let account_id = Self::extract_account_id(&token)?;

        let instructions = Self::build_instructions(&request.messages);
        let input = Self::build_input(&request.messages);

        let body = serde_json::json!({
            "model": Self::model_id(&request.model),
            "store": false,
            "stream": true,
            "instructions": instructions,
            "input": input,
            "text": {"verbosity": "medium"},
            "include": ["reasoning.encrypted_content"],
            "tool_choice": "auto",
            "parallel_tool_calls": true
        });

        let resp = self
            .client
            .post(CODEX_URL)
            .header("Authorization", format!("Bearer {}", token))
            .header("chatgpt-account-id", account_id)
            .header("OpenAI-Beta", "responses=experimental")
            .header("originator", "miniclaw")
            .header("accept", "text/event-stream")
            .json(&body)
            .send()
            .await
            .context("codex request")?;

        let status = resp.status();
        let usage = usage_from_headers(resp.headers());
        if !status.is_success() {
            let txt = resp.text().await.unwrap_or_default();
            return Err(anyhow!("codex http {}: {}", status, txt));
        }

        let mut stream = resp.bytes_stream();
        let mut buf = String::new();
        let mut content = String::new();

        while let Some(item) = stream.next().await {
            let chunk = item.context("read stream")?;
            let s = String::from_utf8_lossy(&chunk);
            buf.push_str(&s);

            // Parse SSE by lines
            while let Some(pos) = buf.find('\n') {
                let line = buf[..pos].trim_end_matches('\r').to_string();
                buf = buf[pos + 1..].to_string();

                if !line.starts_with("data:") {
                    continue;
                }
                let data = line.trim_start_matches("data:").trim();
                if data.is_empty() {
                    continue;
                }
                if data == "[DONE]" {
                    break;
                }
                let evt: Value = match serde_json::from_str(data) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                let typ = evt.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if typ == "response.output_text.delta" {
                    if let Some(delta) = evt.get("delta").and_then(|v| v.as_str()) {
                        content.push_str(delta);
                    }
                } else if typ == "response.completed" {
                    // done
                    break;
                }
            }
        }

        Ok(CompletionResponse {
            content,
            model: request.model,
            input_tokens: None,
            output_tokens: None,
            tool_calls: None,
            stop_reason: Some(StopReason::EndTurn),
            usage,
        })
    }
}

#[async_trait]
impl Provider for OpenAICodexProvider {
    fn name(&self) -> &'static str {
        "openai-codex"
    }

    fn supports_model(&self, model: &str) -> bool {
        model.starts_with("openai-codex/")
    }

    async fn complete(&self, request: CompletionRequest) -> Result<CompletionResponse> {
        self.call_codex(request).await
    }

    async fn complete_stream(
        &self,
        _request: CompletionRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<StreamChunk>> + Send>>> {
        Err(anyhow!("streaming not implemented for openai-codex"))
    }
}
