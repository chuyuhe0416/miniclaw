//! Web search tool using Brave Search API

use super::{Tool, ToolResult, ToolDefinition, ToolParameter};
use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;

pub struct WebSearchTool {
    client: Client,
    api_key: String,
}

impl WebSearchTool {
    pub fn new(api_key: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
        }
    }
}

#[derive(Deserialize)]
struct BraveResponse {
    web: Option<BraveWeb>,
}

#[derive(Deserialize)]
struct BraveWeb {
    results: Vec<BraveResult>,
}

#[derive(Deserialize)]
struct BraveResult {
    title: String,
    url: String,
    description: Option<String>,
}

#[async_trait]
impl Tool for WebSearchTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "web_search".to_string(),
            description: "Search the web using Brave Search API".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "query".to_string(),
                    description: "Search query string".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
                ToolParameter {
                    name: "count".to_string(),
                    description: "Number of results (1-10, default 5)".to_string(),
                    param_type: "number".to_string(),
                    required: false,
                },
            ],
        }
    }
    
    async fn execute(&self, args: HashMap<String, Value>) -> Result<ToolResult> {
        let query = args.get("query")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing query parameter"))?;
        
        let count = args.get("count")
            .and_then(|v| v.as_u64())
            .unwrap_or(5)
            .min(10) as usize;
        
        let resp = self.client
            .get("https://api.search.brave.com/res/v1/web/search")
            .header("X-Subscription-Token", &self.api_key)
            .header("Accept", "application/json")
            .query(&[("q", query), ("count", &count.to_string())])
            .send()
            .await?;
        
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await?;
            return Ok(ToolResult::error(format!("Brave API error {}: {}", status, body)));
        }
        
        let brave_resp: BraveResponse = resp.json().await?;
        
        let results: Vec<String> = brave_resp.web
            .map(|w| w.results)
            .unwrap_or_default()
            .into_iter()
            .take(count)
            .map(|r| {
                format!(
                    "**{}**\n{}\n{}",
                    r.title,
                    r.url,
                    r.description.unwrap_or_default()
                )
            })
            .collect();
        
        if results.is_empty() {
            Ok(ToolResult::success("No results found".to_string()))
        } else {
            Ok(ToolResult::success(results.join("\n\n")))
        }
    }
}

/// Web fetch tool - fetches and extracts content from URLs
pub struct WebFetchTool {
    client: Client,
}

impl WebFetchTool {
    pub fn new() -> Self {
        Self {
            client: Client::builder()
                .user_agent("Mozilla/5.0 (compatible; MiniClaw/1.0)")
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .unwrap_or_else(|_| Client::new()),
        }
    }
}

impl Default for WebFetchTool {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for WebFetchTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "web_fetch".to_string(),
            description: "Fetch and extract readable content from a URL".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "url".to_string(),
                    description: "URL to fetch".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
                ToolParameter {
                    name: "max_chars".to_string(),
                    description: "Maximum characters to return (default 10000)".to_string(),
                    param_type: "number".to_string(),
                    required: false,
                },
            ],
        }
    }
    
    async fn execute(&self, args: HashMap<String, Value>) -> Result<ToolResult> {
        let url = args.get("url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing url parameter"))?;
        
        let max_chars = args.get("max_chars")
            .and_then(|v| v.as_u64())
            .unwrap_or(10000) as usize;
        
        let resp = self.client
            .get(url)
            .send()
            .await?;
        
        if !resp.status().is_success() {
            return Ok(ToolResult::error(format!("HTTP error: {}", resp.status())));
        }
        
        let html = resp.text().await?;
        
        // Simple HTML to text extraction
        let text = extract_text_from_html(&html);
        
        // Truncate if needed
        let result = if text.len() > max_chars {
            format!("{}...\n\n[Truncated at {} chars]", &text[..max_chars], max_chars)
        } else {
            text
        };
        
        Ok(ToolResult::success(result))
    }
}

/// Simple HTML to text extraction (strips tags, decodes entities)
fn extract_text_from_html(html: &str) -> String {
    // Remove script and style tags with content
    let mut text = html.to_string();
    
    // Remove script tags
    while let Some(start) = text.find("<script") {
        if let Some(end) = text[start..].find("</script>") {
            text = format!("{}{}", &text[..start], &text[start + end + 9..]);
        } else {
            break;
        }
    }
    
    // Remove style tags
    while let Some(start) = text.find("<style") {
        if let Some(end) = text[start..].find("</style>") {
            text = format!("{}{}", &text[..start], &text[start + end + 8..]);
        } else {
            break;
        }
    }
    
    // Remove all HTML tags
    let mut result = String::new();
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => result.push(c),
            _ => {}
        }
    }
    
    // Decode common HTML entities
    let result = result
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    
    // Collapse whitespace
    let mut prev_whitespace = false;
    let result: String = result
        .chars()
        .filter_map(|c| {
            if c.is_whitespace() {
                if prev_whitespace {
                    None
                } else {
                    prev_whitespace = true;
                    Some(' ')
                }
            } else {
                prev_whitespace = false;
                Some(c)
            }
        })
        .collect();
    
    result.trim().to_string()
}
