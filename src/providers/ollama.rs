//! Ollama (local) provider

use super::{CompletionRequest, CompletionResponse, Message, Provider, Role, StreamChunk};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use futures::{Stream, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::pin::Pin;

pub struct OllamaProvider {
    client: Client,
    base_url: String,
}

impl OllamaProvider {
    pub fn new() -> Self {
        Self {
            client: Client::new(),
            base_url: "http://localhost:11434".to_string(),
        }
    }
    
    pub fn with_base_url(mut self, url: String) -> Self {
        self.base_url = url;
        self
    }
}

impl Default for OllamaProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Serialize)]
struct OllamaRequest {
    model: String,
    messages: Vec<OllamaMessage>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<OllamaOptions>,
}

#[derive(Serialize)]
struct OllamaMessage {
    role: String,
    content: String,
}

#[derive(Serialize)]
struct OllamaOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    num_predict: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
}

#[derive(Deserialize)]
struct OllamaResponse {
    message: OllamaMessageResponse,
    model: String,
    #[serde(default)]
    prompt_eval_count: Option<u32>,
    #[serde(default)]
    eval_count: Option<u32>,
}

#[derive(Deserialize)]
struct OllamaMessageResponse {
    content: String,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct OllamaStreamResponse {
    message: OllamaStreamMessage,
    done: bool,
}

#[derive(Deserialize)]
struct OllamaStreamMessage {
    content: String,
}

fn convert_messages(messages: &[Message]) -> Vec<OllamaMessage> {
    messages.iter().map(|msg| {
        let role = match msg.role {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        OllamaMessage {
            role: role.to_string(),
            content: msg.content.clone(),
        }
    }).collect()
}

#[async_trait]
impl Provider for OllamaProvider {
    fn name(&self) -> &'static str {
        "ollama"
    }
    
    fn supports_model(&self, model: &str) -> bool {
        model.starts_with("ollama/")
    }
    
    async fn complete(&self, request: CompletionRequest) -> Result<CompletionResponse> {
        let model = request.model.strip_prefix("ollama/").unwrap_or(&request.model);
        let messages = convert_messages(&request.messages);
        
        let ollama_req = OllamaRequest {
            model: model.to_string(),
            messages,
            stream: false,
            options: Some(OllamaOptions {
                num_predict: request.max_tokens,
                temperature: request.temperature,
            }),
        };
        
        let resp = self.client
            .post(format!("{}/api/chat", self.base_url))
            .header("Content-Type", "application/json")
            .json(&ollama_req)
            .send()
            .await?;
        
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await?;
            return Err(anyhow!("Ollama API error {}: {}", status, body));
        }
        
        let ollama_resp: OllamaResponse = resp.json().await?;
        
        Ok(CompletionResponse {
            content: ollama_resp.message.content,
            model: ollama_resp.model,
            input_tokens: ollama_resp.prompt_eval_count,
            output_tokens: ollama_resp.eval_count,
            tool_calls: None,
            stop_reason: None,
            usage: None,
        })
    }
    
    async fn complete_stream(
        &self,
        request: CompletionRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<StreamChunk>> + Send>>> {
        let model = request.model.strip_prefix("ollama/").unwrap_or(&request.model);
        let messages = convert_messages(&request.messages);
        
        let ollama_req = OllamaRequest {
            model: model.to_string(),
            messages,
            stream: true,
            options: Some(OllamaOptions {
                num_predict: request.max_tokens,
                temperature: request.temperature,
            }),
        };
        
        let resp = self.client
            .post(format!("{}/api/chat", self.base_url))
            .header("Content-Type", "application/json")
            .json(&ollama_req)
            .send()
            .await?;
        
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await?;
            return Err(anyhow!("Ollama API error {}: {}", status, body));
        }
        
        let stream = resp.bytes_stream().map(move |chunk| {
            let chunk = chunk.map_err(|e| anyhow!("Stream error: {}", e))?;
            let text = String::from_utf8_lossy(&chunk);
            
            let mut result_delta = String::new();
            let mut done = false;
            
            for line in text.lines() {
                if let Ok(resp) = serde_json::from_str::<OllamaStreamResponse>(line) {
                    result_delta.push_str(&resp.message.content);
                    done = resp.done;
                }
            }
            
            Ok(StreamChunk { delta: result_delta, done })
        });
        
        Ok(Box::pin(stream))
    }
}
