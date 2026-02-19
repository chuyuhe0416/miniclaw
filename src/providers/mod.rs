//! AI Provider abstraction layer
//! Supports: Claude, OpenAI, DeepSeek, Gemini, Ollama, GitHub Copilot, and more

pub mod anthropic;
pub mod openai;
pub mod deepseek;
pub mod gemini;
pub mod ollama;
pub mod copilot;
pub mod openai_codex;

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::pin::Pin;
use std::collections::HashMap;
use futures::Stream;
use reqwest::header::HeaderMap;

/// A single message in a conversation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// Optional image as base64 encoded data (for vision models)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_base64: Option<String>,
}

/// A tool call from the model
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: HashMap<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
}

/// Provider-agnostic completion request
#[derive(Debug, Clone)]
pub struct CompletionRequest {
    pub model: String,
    pub messages: Vec<Message>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f32>,
    pub stream: bool,
    pub tools: Option<Vec<Value>>,  // Tool definitions in provider format
}

/// A chunk of streamed response
#[derive(Debug, Clone)]
pub struct StreamChunk {
    pub delta: String,
    pub done: bool,
}

#[derive(Debug, Clone)]
pub struct UsageWindow {
    pub name: String,
    pub remaining: Option<f32>,
    pub limit: Option<f32>,
    pub reset_seconds: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct ProviderUsage {
    pub windows: Vec<UsageWindow>,
}

/// Provider-agnostic completion response
#[derive(Debug, Clone)]
pub struct CompletionResponse {
    pub content: String,
    pub model: String,
    pub input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
    pub tool_calls: Option<Vec<ToolCall>>,
    pub stop_reason: Option<StopReason>,
    pub usage: Option<ProviderUsage>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    Other(String),
}

/// Trait that all AI providers must implement
#[async_trait]
pub trait Provider: Send + Sync {
    /// Provider name (e.g., "anthropic", "openai")
    fn name(&self) -> &'static str;
    
    /// Check if this provider can handle the given model
    fn supports_model(&self, model: &str) -> bool;
    
    /// Non-streaming completion
    async fn complete(&self, request: CompletionRequest) -> Result<CompletionResponse>;
    
    /// Streaming completion
    async fn complete_stream(
        &self,
        request: CompletionRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<StreamChunk>> + Send>>>;
}

/// Registry of all available providers
pub struct ProviderRegistry {
    providers: Vec<Box<dyn Provider>>,
}

impl ProviderRegistry {
    pub fn new() -> Self {
        Self { providers: Vec::new() }
    }
    
    pub fn register(&mut self, provider: Box<dyn Provider>) {
        tracing::info!("Registered provider: {}", provider.name());
        self.providers.push(provider);
    }
    
    /// Find a provider that supports the given model
    pub fn find_provider(&self, model: &str) -> Option<&dyn Provider> {
        // Check for explicit provider prefix (e.g., "anthropic/claude-3")
        if let Some((provider_name, _)) = model.split_once('/') {
            for p in &self.providers {
                if p.name() == provider_name {
                    return Some(p.as_ref());
                }
            }
        }
        
        // Otherwise, find first provider that supports this model
        for p in &self.providers {
            if p.supports_model(model) {
                return Some(p.as_ref());
            }
        }
        
        None
    }
    
    /// List all registered providers
    pub fn list(&self) -> Vec<&str> {
        self.providers.iter().map(|p| p.name()).collect()
    }
}

impl Default for ProviderRegistry {
    fn default() -> Self {
        Self::new()
    }
}

pub fn usage_from_headers(headers: &HeaderMap) -> Option<ProviderUsage> {
    // Common header families seen across providers/proxies.
    let req_remaining = header_f32(headers, &["x-ratelimit-remaining-requests", "x-ratelimit-remaining"]);
    let req_limit = header_f32(headers, &["x-ratelimit-limit-requests", "x-ratelimit-limit"]);
    let req_reset = header_reset_seconds(headers, &["x-ratelimit-reset-requests", "x-ratelimit-reset"]);

    let day_remaining = header_f32(headers, &["x-ratelimit-remaining-day", "x-ratelimit-day-remaining"]);
    let day_limit = header_f32(headers, &["x-ratelimit-limit-day", "x-ratelimit-day-limit"]);
    let day_reset = header_reset_seconds(headers, &["x-ratelimit-reset-day", "x-ratelimit-day-reset"]);

    let mut windows = Vec::new();
    if req_remaining.is_some() || req_limit.is_some() || req_reset.is_some() {
        windows.push(UsageWindow {
            name: "5h".to_string(),
            remaining: req_remaining,
            limit: req_limit,
            reset_seconds: req_reset,
        });
    }
    if day_remaining.is_some() || day_limit.is_some() || day_reset.is_some() {
        windows.push(UsageWindow {
            name: "day".to_string(),
            remaining: day_remaining,
            limit: day_limit,
            reset_seconds: day_reset,
        });
    }

    if windows.is_empty() {
        None
    } else {
        Some(ProviderUsage { windows })
    }
}

fn header_f32(headers: &HeaderMap, names: &[&str]) -> Option<f32> {
    for name in names {
        if let Some(v) = headers.get(*name) {
            if let Ok(s) = v.to_str() {
                if let Ok(n) = s.trim().parse::<f32>() {
                    return Some(n);
                }
            }
        }
    }
    None
}

fn header_reset_seconds(headers: &HeaderMap, names: &[&str]) -> Option<i64> {
    for name in names {
        if let Some(v) = headers.get(*name) {
            if let Ok(s) = v.to_str() {
                let t = s.trim();
                if let Ok(n) = t.parse::<i64>() {
                    // if it's an absolute epoch second in the future, convert to remaining seconds
                    let now = chrono::Utc::now().timestamp();
                    return Some(if n > now { n - now } else { n.max(0) });
                }
                // "15m", "2h", "30s"
                if let Some(n) = parse_duration_token(t) {
                    return Some(n);
                }
            }
        }
    }
    None
}

fn parse_duration_token(s: &str) -> Option<i64> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(v) = s.strip_suffix('s') {
        return v.parse::<i64>().ok();
    }
    if let Some(v) = s.strip_suffix('m') {
        return v.parse::<i64>().ok().map(|n| n * 60);
    }
    if let Some(v) = s.strip_suffix('h') {
        return v.parse::<i64>().ok().map(|n| n * 3600);
    }
    None
}
