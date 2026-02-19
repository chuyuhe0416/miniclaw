//! Anthropic Claude provider

use super::{CompletionRequest, CompletionResponse, Message, Provider, Role, StreamChunk};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use futures::{Stream, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::pin::Pin;

pub struct AnthropicProvider {
    client: Client,
    api_key: String,
    base_url: String,
}

impl AnthropicProvider {
    pub fn new(api_key: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            base_url: "https://api.anthropic.com".to_string(),
        }
    }
    
    pub fn with_base_url(mut self, url: String) -> Self {
        self.base_url = url;
        self
    }
}

#[derive(Serialize)]
struct ClaudeRequest {
    model: String,
    messages: Vec<ClaudeMessage>,
    max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    stream: bool,
}

#[derive(Serialize)]
struct ClaudeMessage {
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct ClaudeResponse {
    content: Vec<ClaudeContent>,
    model: String,
    usage: ClaudeUsage,
}

#[derive(Deserialize)]
struct ClaudeContent {
    text: String,
}

#[derive(Deserialize)]
struct ClaudeUsage {
    input_tokens: u32,
    output_tokens: u32,
}

fn convert_messages(messages: &[Message]) -> (Option<String>, Vec<ClaudeMessage>) {
    let mut system = None;
    let mut result = Vec::new();
    
    for msg in messages {
        match msg.role {
            Role::System => {
                system = Some(msg.content.clone());
            }
            Role::User => {
                result.push(ClaudeMessage {
                    role: "user".to_string(),
                    content: msg.content.clone(),
                });
            }
            Role::Assistant => {
                result.push(ClaudeMessage {
                    role: "assistant".to_string(),
                    content: msg.content.clone(),
                });
            }
        }
    }
    
    (system, result)
}

#[async_trait]
impl Provider for AnthropicProvider {
    fn name(&self) -> &'static str {
        "anthropic"
    }
    
    fn supports_model(&self, model: &str) -> bool {
        let model = model.strip_prefix("anthropic/").unwrap_or(model);
        model.starts_with("claude")
    }
    
    async fn complete(&self, request: CompletionRequest) -> Result<CompletionResponse> {
        let model = request.model.strip_prefix("anthropic/").unwrap_or(&request.model);
        let (system, messages) = convert_messages(&request.messages);
        
        let claude_req = ClaudeRequest {
            model: model.to_string(),
            messages,
            max_tokens: request.max_tokens.unwrap_or(4096),
            system,
            temperature: request.temperature,
            stream: false,
        };
        
        let resp = self.client
            .post(format!("{}/v1/messages", self.base_url))
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .header("Content-Type", "application/json")
            .json(&claude_req)
            .send()
            .await?;
        
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await?;
            return Err(anyhow!("Anthropic API error {}: {}", status, body));
        }
        
        let claude_resp: ClaudeResponse = resp.json().await?;
        let content = claude_resp.content
            .first()
            .map(|c| c.text.clone())
            .unwrap_or_default();
        
        Ok(CompletionResponse {
            content,
            model: claude_resp.model,
            input_tokens: Some(claude_resp.usage.input_tokens),
            output_tokens: Some(claude_resp.usage.output_tokens),
            tool_calls: None,
            stop_reason: None,
            usage: None,
        })
    }
    
    async fn complete_stream(
        &self,
        request: CompletionRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<StreamChunk>> + Send>>> {
        let model = request.model.strip_prefix("anthropic/").unwrap_or(&request.model);
        let (system, messages) = convert_messages(&request.messages);
        
        let claude_req = ClaudeRequest {
            model: model.to_string(),
            messages,
            max_tokens: request.max_tokens.unwrap_or(4096),
            system,
            temperature: request.temperature,
            stream: true,
        };
        
        let resp = self.client
            .post(format!("{}/v1/messages", self.base_url))
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .header("Content-Type", "application/json")
            .json(&claude_req)
            .send()
            .await?;
        
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await?;
            return Err(anyhow!("Anthropic API error {}: {}", status, body));
        }
        
        let stream = resp.bytes_stream().map(move |chunk| {
            let chunk = chunk.map_err(|e| anyhow!("Stream error: {}", e))?;
            let text = String::from_utf8_lossy(&chunk);
            
            let mut result_delta = String::new();
            let mut done = false;
            
            for line in text.lines() {
                if line.starts_with("data: ") {
                    let data = &line[6..];
                    if let Ok(event) = serde_json::from_str::<serde_json::Value>(data) {
                        if event["type"] == "content_block_delta" {
                            if let Some(delta) = event["delta"]["text"].as_str() {
                                result_delta.push_str(delta);
                            }
                        } else if event["type"] == "message_stop" {
                            done = true;
                        }
                    }
                }
            }
            
            Ok(StreamChunk { delta: result_delta, done })
        });
        
        Ok(Box::pin(stream))
    }
}
