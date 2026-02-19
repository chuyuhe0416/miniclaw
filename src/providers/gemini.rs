//! Google Gemini provider

use super::{usage_from_headers, CompletionRequest, CompletionResponse, Message, Provider, Role, StreamChunk};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use futures::{Stream, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::pin::Pin;

pub struct GeminiProvider {
    client: Client,
    auth: GeminiAuth,
    base_url: String,
}

enum GeminiAuth {
    ApiKey(String),
    OAuthBearer(String),
}

impl GeminiProvider {
    pub fn new(api_key: String) -> Self {
        Self {
            client: Client::new(),
            auth: GeminiAuth::ApiKey(api_key),
            base_url: "https://generativelanguage.googleapis.com".to_string(),
        }
    }

    pub fn from_oauth(access_token: String) -> Self {
        Self {
            client: Client::new(),
            auth: GeminiAuth::OAuthBearer(access_token),
            base_url: "https://generativelanguage.googleapis.com".to_string(),
        }
    }
    
    pub fn with_base_url(mut self, url: String) -> Self {
        self.base_url = url;
        self
    }
}

#[derive(Serialize)]
struct GeminiRequest {
    contents: Vec<GeminiContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system_instruction: Option<GeminiContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    generation_config: Option<GeminiGenerationConfig>,
}

#[derive(Serialize, Clone)]
struct GeminiContent {
    role: String,
    parts: Vec<GeminiPart>,
}

#[derive(Serialize, Clone)]
struct GeminiPart {
    text: String,
}

#[derive(Serialize)]
struct GeminiGenerationConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    max_output_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
}

#[derive(Deserialize)]
struct GeminiResponse {
    candidates: Vec<GeminiCandidate>,
    #[serde(rename = "usageMetadata")]
    usage_metadata: Option<GeminiUsage>,
}

#[derive(Deserialize)]
struct GeminiCandidate {
    content: GeminiContentResponse,
}

#[derive(Deserialize)]
struct GeminiContentResponse {
    parts: Vec<GeminiPartResponse>,
}

#[derive(Deserialize)]
struct GeminiPartResponse {
    text: Option<String>,
}

#[derive(Deserialize)]
struct GeminiUsage {
    #[serde(rename = "promptTokenCount")]
    prompt_token_count: Option<u32>,
    #[serde(rename = "candidatesTokenCount")]
    candidates_token_count: Option<u32>,
}

fn convert_messages(messages: &[Message]) -> (Option<GeminiContent>, Vec<GeminiContent>) {
    let mut system = None;
    let mut contents = Vec::new();
    
    for msg in messages {
        match msg.role {
            Role::System => {
                system = Some(GeminiContent {
                    role: "user".to_string(),
                    parts: vec![GeminiPart { text: msg.content.clone() }],
                });
            }
            Role::User => {
                contents.push(GeminiContent {
                    role: "user".to_string(),
                    parts: vec![GeminiPart { text: msg.content.clone() }],
                });
            }
            Role::Assistant => {
                contents.push(GeminiContent {
                    role: "model".to_string(),
                    parts: vec![GeminiPart { text: msg.content.clone() }],
                });
            }
        }
    }
    
    (system, contents)
}

#[async_trait]
impl Provider for GeminiProvider {
    fn name(&self) -> &'static str {
        "gemini"
    }
    
    fn supports_model(&self, model: &str) -> bool {
        let model = model.strip_prefix("gemini/").unwrap_or(model);
        model.starts_with("gemini")
    }
    
    async fn complete(&self, request: CompletionRequest) -> Result<CompletionResponse> {
        let model = request.model.strip_prefix("gemini/").unwrap_or(&request.model);
        let (system, contents) = convert_messages(&request.messages);
        
        let gemini_req = GeminiRequest {
            contents,
            system_instruction: system,
            generation_config: Some(GeminiGenerationConfig {
                max_output_tokens: request.max_tokens,
                temperature: request.temperature,
            }),
        };
        
        let url = match &self.auth {
            GeminiAuth::ApiKey(key) => format!(
                "{}/v1beta/models/{}:generateContent?key={}",
                self.base_url, model, key
            ),
            GeminiAuth::OAuthBearer(_) => format!(
                "{}/v1beta/models/{}:generateContent",
                self.base_url, model
            ),
        };

        let mut req = self.client
            .post(&url)
            .header("Content-Type", "application/json");

        if let GeminiAuth::OAuthBearer(token) = &self.auth {
            req = req.header("Authorization", format!("Bearer {}", token));
        }

        let resp = req
            .json(&gemini_req)
            .send()
            .await?;
        
        let usage = usage_from_headers(resp.headers());
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await?;
            return Err(anyhow!("Gemini API error {}: {}", status, body));
        }
        
        let gemini_resp: GeminiResponse = resp.json().await?;
        let content = gemini_resp.candidates
            .first()
            .and_then(|c| c.content.parts.first())
            .and_then(|p| p.text.clone())
            .unwrap_or_default();
        
        Ok(CompletionResponse {
            content,
            model: model.to_string(),
            input_tokens: gemini_resp.usage_metadata.as_ref().and_then(|u| u.prompt_token_count),
            output_tokens: gemini_resp.usage_metadata.as_ref().and_then(|u| u.candidates_token_count),
            tool_calls: None,
            stop_reason: None,
            usage,
        })
    }
    
    async fn complete_stream(
        &self,
        request: CompletionRequest,
    ) -> Result<Pin<Box<dyn Stream<Item = Result<StreamChunk>> + Send>>> {
        let model = request.model.strip_prefix("gemini/").unwrap_or(&request.model);
        let (system, contents) = convert_messages(&request.messages);
        
        let gemini_req = GeminiRequest {
            contents,
            system_instruction: system,
            generation_config: Some(GeminiGenerationConfig {
                max_output_tokens: request.max_tokens,
                temperature: request.temperature,
            }),
        };
        
        let url = match &self.auth {
            GeminiAuth::ApiKey(key) => format!(
                "{}/v1beta/models/{}:streamGenerateContent?key={}",
                self.base_url, model, key
            ),
            GeminiAuth::OAuthBearer(_) => format!(
                "{}/v1beta/models/{}:streamGenerateContent",
                self.base_url, model
            ),
        };

        let mut req = self.client
            .post(&url)
            .header("Content-Type", "application/json");

        if let GeminiAuth::OAuthBearer(token) = &self.auth {
            req = req.header("Authorization", format!("Bearer {}", token));
        }

        let resp = req
            .json(&gemini_req)
            .send()
            .await?;
        
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await?;
            return Err(anyhow!("Gemini API error {}: {}", status, body));
        }
        
        let stream = resp.bytes_stream().map(move |chunk| {
            let chunk = chunk.map_err(|e| anyhow!("Stream error: {}", e))?;
            let text = String::from_utf8_lossy(&chunk);
            
            let mut result_delta = String::new();
            let done = false;
            
            if let Ok(resp) = serde_json::from_str::<GeminiResponse>(&text) {
                if let Some(candidate) = resp.candidates.first() {
                    if let Some(part) = candidate.content.parts.first() {
                        if let Some(ref t) = part.text {
                            result_delta.push_str(t);
                        }
                    }
                }
            }
            
            Ok(StreamChunk { delta: result_delta, done })
        });
        
        Ok(Box::pin(stream))
    }
}
