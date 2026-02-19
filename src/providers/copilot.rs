//! GitHub Copilot provider
//! Uses OpenAI-compatible API with GitHub's endpoint

use super::{usage_from_headers, CompletionRequest, CompletionResponse, Message, Provider, Role, StreamChunk, ToolCall, StopReason};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use futures::{Stream, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::pin::Pin;
use std::sync::Arc;
use std::collections::HashMap;
use tokio::sync::RwLock;

pub struct CopilotProvider {
    client: Client,
    /// Either an OAuth token (gho_xxx) or path to clawdbot token file
    auth_source: AuthSource,
    base_url: String,
    /// Cached API token
    cached_token: Arc<RwLock<Option<CachedToken>>>,
}

enum AuthSource {
    OAuthToken(String),
    ClawdbotTokenFile(String),
}

struct CachedToken {
    token: String,
    expires_at: u64,
}

impl CopilotProvider {
    pub fn new(oauth_token: String) -> Self {
        Self {
            client: Client::new(),
            auth_source: AuthSource::OAuthToken(oauth_token),
            base_url: "https://api.githubcopilot.com".to_string(),
            cached_token: Arc::new(RwLock::new(None)),
        }
    }
    
    /// Create from clawdbot's stored token file
    pub fn from_clawdbot() -> Self {
        let token_path = dirs::home_dir()
            .map(|h| h.join(".clawdbot/credentials/github-copilot.token.json"))
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        
        Self {
            client: Client::new(),
            auth_source: AuthSource::ClawdbotTokenFile(token_path),
            base_url: "https://api.githubcopilot.com".to_string(),
            cached_token: Arc::new(RwLock::new(None)),
        }
    }
    
    pub fn with_base_url(mut self, url: String) -> Self {
        self.base_url = url;
        self
    }
    
    /// Get a valid API token
    async fn get_api_token(&self) -> Result<String> {
        // Check cache first
        {
            let cache = self.cached_token.read().await;
            if let Some(ref cached) = *cache {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs();
                // Token valid for at least 5 more minutes
                if cached.expires_at > now + 300 {
                    return Ok(cached.token.clone());
                }
            }
        }
        
        // Get fresh token based on auth source
        let (token, expires_at) = match &self.auth_source {
            AuthSource::OAuthToken(oauth_token) => {
                self.exchange_oauth_token(oauth_token).await?
            }
            AuthSource::ClawdbotTokenFile(path) => {
                self.read_clawdbot_token(path).await?
            }
        };
        
        // Cache the token
        {
            let mut cache = self.cached_token.write().await;
            *cache = Some(CachedToken { token: token.clone(), expires_at });
        }
        
        Ok(token)
    }
    
    async fn exchange_oauth_token(&self, oauth_token: &str) -> Result<(String, u64)> {
        let resp = self.client
            .get("https://api.github.com/copilot_internal/v2/token")
            .header("Authorization", format!("token {}", oauth_token))
            .header("User-Agent", "MiniClaw/0.1")
            .header("Accept", "application/json")
            .send()
            .await?;
        
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await?;
            return Err(anyhow!("Failed to get Copilot token {}: {}", status, body));
        }
        
        #[derive(Deserialize)]
        struct TokenResponse {
            token: String,
            expires_at: Option<u64>,
        }
        
        let token_resp: TokenResponse = resp.json().await?;
        let expires_at = token_resp.expires_at.unwrap_or(0);
        Ok((token_resp.token, expires_at))
    }
    
    async fn read_clawdbot_token(&self, path: &str) -> Result<(String, u64)> {
        let content = tokio::fs::read_to_string(path).await
            .map_err(|e| anyhow!("Failed to read clawdbot token file {}: {}", path, e))?;
        
        #[derive(Deserialize)]
        struct ClawdbotToken {
            token: String,
            #[serde(rename = "expiresAt")]
            expires_at: u64,
        }
        
        let token_data: ClawdbotToken = serde_json::from_str(&content)
            .map_err(|e| anyhow!("Failed to parse clawdbot token: {}", e))?;
        
        // expiresAt is in milliseconds, convert to seconds
        let expires_at = token_data.expires_at / 1000;
        
        Ok((token_data.token, expires_at))
    }
}

#[derive(Serialize)]
struct CopilotRequest {
    model: String,
    messages: Vec<CopilotMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<Value>>,
}

#[derive(Serialize)]
struct CopilotMessage {
    role: String,
    /// Content can be a string or an array (for vision)
    content: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<CopilotToolCallOut>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
}

#[derive(Serialize)]
struct CopilotToolCallOut {
    id: String,
    #[serde(rename = "type")]
    call_type: String,
    function: CopilotFunctionCallOut,
}

#[derive(Serialize)]
struct CopilotFunctionCallOut {
    name: String,
    arguments: String,
}

#[derive(Deserialize)]
struct CopilotResponse {
    choices: Vec<CopilotChoice>,
    model: String,
    usage: Option<CopilotUsage>,
}

#[derive(Deserialize)]
struct CopilotChoice {
    message: CopilotMessageResponse,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct CopilotMessageResponse {
    content: Option<String>,
    tool_calls: Option<Vec<CopilotToolCallIn>>,
}

#[derive(Deserialize)]
struct CopilotToolCallIn {
    id: String,
    function: CopilotFunctionCallIn,
}

#[derive(Deserialize)]
struct CopilotFunctionCallIn {
    name: String,
    arguments: String,
}

#[derive(Deserialize)]
struct CopilotUsage {
    prompt_tokens: u32,
    completion_tokens: u32,
}

#[derive(Deserialize)]
struct CopilotStreamChunk {
    choices: Vec<CopilotStreamChoice>,
}

#[derive(Deserialize)]
struct CopilotStreamChoice {
    delta: CopilotStreamDelta,
    finish_reason: Option<String>,
}

#[derive(Deserialize, Default)]
struct CopilotStreamDelta {
    #[serde(default)]
    content: Option<String>,
}

fn convert_messages(messages: &[Message]) -> Vec<CopilotMessage> {
    messages.iter().map(|msg| {
        let role = match msg.role {
            Role::System => "system",
            Role::User => {
                // Tool results use "tool" role
                if msg.tool_call_id.is_some() {
                    "tool"
                } else {
                    "user"
                }
            },
            Role::Assistant => "assistant",
        };
        
        // Convert tool calls if present
        let tool_calls = msg.tool_calls.as_ref().map(|tcs| {
            tcs.iter().map(|tc| CopilotToolCallOut {
                id: tc.id.clone(),
                call_type: "function".to_string(),
                function: CopilotFunctionCallOut {
                    name: tc.name.clone(),
                    arguments: serde_json::to_string(&tc.arguments).unwrap_or_default(),
                },
            }).collect()
        });
        
        // Build content - use array format for images (vision)
        let content = if let Some(ref image_b64) = msg.image_base64 {
            // Vision format: array of content parts
            serde_json::json!([
                {
                    "type": "text",
                    "text": msg.content.clone()
                },
                {
                    "type": "image_url",
                    "image_url": {
                        "url": format!("data:image/jpeg;base64,{}", image_b64)
                    }
                }
            ])
        } else {
            // Plain text
            serde_json::Value::String(msg.content.clone())
        };
        
        CopilotMessage {
            role: role.to_string(),
            content,
            tool_calls,
            tool_call_id: msg.tool_call_id.clone(),
        }
    }).collect()
}

#[async_trait]
impl Provider for CopilotProvider {
    fn name(&self) -> &'static str {
        "github-copilot"
    }
    
    fn supports_model(&self, model: &str) -> bool {
        let model = model.strip_prefix("github-copilot/").unwrap_or(model);
        // Copilot supports various models including Claude and GPT
        model.starts_with("gpt-") 
            || model.starts_with("claude")
            || model.starts_with("o1")
            || model.starts_with("o3")
    }
    
    async fn complete(&self, request: CompletionRequest) -> Result<CompletionResponse> {
        let model = request.model.strip_prefix("github-copilot/").unwrap_or(&request.model);
        let messages = convert_messages(&request.messages);
        
        // Get fresh API token
        let api_token = self.get_api_token().await?;
        
        let copilot_req = CopilotRequest {
            model: model.to_string(),
            messages,
            max_tokens: request.max_tokens,
            temperature: request.temperature,
            stream: false,
            tools: request.tools,
        };
        
        let resp = self.client
            .post(format!("{}/chat/completions", self.base_url))
            .header("Authorization", format!("Bearer {}", api_token))
            .header("Content-Type", "application/json")
            .header("Editor-Version", "vscode/1.85.0")
            .header("Editor-Plugin-Version", "copilot-chat/0.12.0")
            .header("Openai-Intent", "conversation-panel")
            .json(&copilot_req)
            .send()
            .await?;
        
        let usage = usage_from_headers(resp.headers());
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await?;
            return Err(anyhow!("Copilot API error {}: {}", status, body));
        }
        
        let copilot_resp: CopilotResponse = resp.json().await?;
        let choice = copilot_resp.choices.first();
        
        let content = choice
            .and_then(|c| c.message.content.clone())
            .unwrap_or_default();
        
        // Parse tool calls if present
        let tool_calls = choice
            .and_then(|c| c.message.tool_calls.as_ref())
            .map(|tcs| {
                tcs.iter().map(|tc| {
                    let arguments: HashMap<String, Value> = serde_json::from_str(&tc.function.arguments)
                        .unwrap_or_default();
                    ToolCall {
                        id: tc.id.clone(),
                        name: tc.function.name.clone(),
                        arguments,
                    }
                }).collect()
            });
        
        // Determine stop reason
        let stop_reason = choice
            .and_then(|c| c.finish_reason.as_ref())
            .map(|r| match r.as_str() {
                "stop" => StopReason::EndTurn,
                "tool_calls" => StopReason::ToolUse,
                "length" => StopReason::MaxTokens,
                other => StopReason::Other(other.to_string()),
            });
        
        Ok(CompletionResponse {
            content,
            model: copilot_resp.model,
            input_tokens: copilot_resp.usage.as_ref().map(|u| u.prompt_tokens),
            output_tokens: copilot_resp.usage.as_ref().map(|u| u.completion_tokens),
            tool_calls,
            stop_reason,
            usage,
        })
    }
    
    async fn complete_stream(
        &self,
        request: CompletionRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<StreamChunk>> + Send>>> {
        let model = request.model.strip_prefix("github-copilot/").unwrap_or(&request.model);
        let messages = convert_messages(&request.messages);
        
        // Get fresh API token
        let api_token = self.get_api_token().await?;
        
        let copilot_req = CopilotRequest {
            model: model.to_string(),
            messages,
            max_tokens: request.max_tokens,
            temperature: request.temperature,
            stream: true,
            tools: request.tools,
        };
        
        let resp = self.client
            .post(format!("{}/chat/completions", self.base_url))
            .header("Authorization", format!("Bearer {}", api_token))
            .header("Content-Type", "application/json")
            .header("Editor-Version", "vscode/1.85.0")
            .header("Editor-Plugin-Version", "copilot-chat/0.12.0")
            .header("Openai-Intent", "conversation-panel")
            .json(&copilot_req)
            .send()
            .await?;
        
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await?;
            return Err(anyhow!("Copilot API error {}: {}", status, body));
        }
        
        let stream = resp.bytes_stream().map(move |chunk| {
            let chunk = chunk.map_err(|e| anyhow!("Stream error: {}", e))?;
            let text = String::from_utf8_lossy(&chunk);
            
            let mut result_delta = String::new();
            let mut done = false;
            
            for line in text.lines() {
                if line == "data: [DONE]" {
                    done = true;
                    continue;
                }
                if let Some(data) = line.strip_prefix("data: ") {
                    if let Ok(chunk) = serde_json::from_str::<CopilotStreamChunk>(data) {
                        if let Some(choice) = chunk.choices.first() {
                            if let Some(content) = &choice.delta.content {
                                result_delta.push_str(content);
                            }
                            if choice.finish_reason.is_some() {
                                done = true;
                            }
                        }
                    }
                }
            }
            
            Ok(StreamChunk { delta: result_delta, done })
        });
        
        Ok(Box::pin(stream))
    }
}
