//! DeepSeek provider

use super::{CompletionRequest, CompletionResponse, Message, Provider, Role, StreamChunk};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use futures::{Stream, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::pin::Pin;

pub struct DeepSeekProvider {
    client: Client,
    api_key: String,
    base_url: String,
}

impl DeepSeekProvider {
    pub fn new(api_key: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            base_url: "https://api.deepseek.com".to_string(),
        }
    }
    
    pub fn with_base_url(mut self, url: String) -> Self {
        self.base_url = url;
        self
    }
}

#[derive(Serialize)]
struct DeepSeekRequest {
    model: String,
    messages: Vec<DeepSeekMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    stream: bool,
}

#[derive(Serialize)]
struct DeepSeekMessage {
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct DeepSeekResponse {
    choices: Vec<DeepSeekChoice>,
    model: String,
    usage: Option<DeepSeekUsage>,
}

#[derive(Deserialize)]
struct DeepSeekChoice {
    message: DeepSeekMessageResponse,
}

#[derive(Deserialize)]
struct DeepSeekMessageResponse {
    content: Option<String>,
}

#[derive(Deserialize)]
struct DeepSeekUsage {
    prompt_tokens: u32,
    completion_tokens: u32,
}

fn convert_messages(messages: &[Message]) -> Vec<DeepSeekMessage> {
    messages.iter().map(|msg| {
        let role = match msg.role {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        DeepSeekMessage {
            role: role.to_string(),
            content: msg.content.clone(),
        }
    }).collect()
}

#[async_trait]
impl Provider for DeepSeekProvider {
    fn name(&self) -> &'static str {
        "deepseek"
    }
    
    fn supports_model(&self, model: &str) -> bool {
        let model = model.strip_prefix("deepseek/").unwrap_or(model);
        model.starts_with("deepseek")
    }
    
    async fn complete(&self, request: CompletionRequest) -> Result<CompletionResponse> {
        let model = request.model.strip_prefix("deepseek/").unwrap_or(&request.model);
        let messages = convert_messages(&request.messages);
        
        let deepseek_req = DeepSeekRequest {
            model: model.to_string(),
            messages,
            max_tokens: request.max_tokens,
            temperature: request.temperature,
            stream: false,
        };
        
        let resp = self.client
            .post(format!("{}/v1/chat/completions", self.base_url))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&deepseek_req)
            .send()
            .await?;
        
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await?;
            return Err(anyhow!("DeepSeek API error {}: {}", status, body));
        }
        
        let deepseek_resp: DeepSeekResponse = resp.json().await?;
        let content = deepseek_resp.choices
            .first()
            .and_then(|c| c.message.content.clone())
            .unwrap_or_default();
        
        Ok(CompletionResponse {
            content,
            model: deepseek_resp.model,
            input_tokens: deepseek_resp.usage.as_ref().map(|u| u.prompt_tokens),
            output_tokens: deepseek_resp.usage.as_ref().map(|u| u.completion_tokens),
            tool_calls: None,
            stop_reason: None,
            usage: None,
        })
    }
    
    async fn complete_stream(
        &self,
        request: CompletionRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<StreamChunk>> + Send>>> {
        let model = request.model.strip_prefix("deepseek/").unwrap_or(&request.model);
        let messages = convert_messages(&request.messages);
        
        let deepseek_req = DeepSeekRequest {
            model: model.to_string(),
            messages,
            max_tokens: request.max_tokens,
            temperature: request.temperature,
            stream: true,
        };
        
        let resp = self.client
            .post(format!("{}/v1/chat/completions", self.base_url))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&deepseek_req)
            .send()
            .await?;
        
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await?;
            return Err(anyhow!("DeepSeek API error {}: {}", status, body));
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
                    if let Ok(chunk) = serde_json::from_str::<serde_json::Value>(data) {
                        if let Some(delta) = chunk["choices"][0]["delta"]["content"].as_str() {
                            result_delta.push_str(delta);
                        }
                        if chunk["choices"][0]["finish_reason"].as_str().is_some() {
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
