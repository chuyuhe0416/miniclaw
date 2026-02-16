//! Tool system for MiniClaw
//! Provides function calling capabilities similar to Clawdbot

pub mod exec;
pub mod file;
pub mod web;
pub mod memory;
pub mod cron;
pub mod tts;
pub mod browser;

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// Tool parameter definition
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolParameter {
    pub name: String,
    pub description: String,
    pub param_type: String,  // "string", "number", "boolean", "array", "object"
    pub required: bool,
}

/// Tool definition for function calling
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Vec<ToolParameter>,
}

/// Result of a tool execution
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolResult {
    pub success: bool,
    pub output: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Optional file attachment (for TTS, screenshots, etc.)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment: Option<ToolAttachment>,
}

/// File attachment from a tool
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolAttachment {
    pub path: String,
    pub mime_type: String,
}

impl ToolResult {
    pub fn success(output: impl Into<String>) -> Self {
        Self {
            success: true,
            output: output.into(),
            error: None,
            attachment: None,
        }
    }
    
    pub fn success_with_attachment(output: impl Into<String>, path: impl Into<String>, mime_type: impl Into<String>) -> Self {
        Self {
            success: true,
            output: output.into(),
            error: None,
            attachment: Some(ToolAttachment {
                path: path.into(),
                mime_type: mime_type.into(),
            }),
        }
    }
    
    pub fn error(error: impl Into<String>) -> Self {
        Self {
            success: false,
            output: String::new(),
            error: Some(error.into()),
            attachment: None,
        }
    }
}

/// Tool trait - implement this for each tool
#[async_trait]
pub trait Tool: Send + Sync {
    /// Get tool definition for function calling
    fn definition(&self) -> ToolDefinition;
    
    /// Execute the tool with given parameters
    async fn execute(&self, params: HashMap<String, Value>) -> Result<ToolResult>;
}

/// Registry of available tools
pub struct ToolRegistry {
    tools: HashMap<String, Arc<dyn Tool>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self {
            tools: HashMap::new(),
        }
    }
    
    pub fn register(&mut self, tool: Arc<dyn Tool>) {
        let def = tool.definition();
        self.tools.insert(def.name.clone(), tool);
    }
    
    pub fn get(&self, name: &str) -> Option<&Arc<dyn Tool>> {
        self.tools.get(name)
    }
    
    pub fn definitions(&self) -> Vec<ToolDefinition> {
        self.tools.values().map(|t| t.definition()).collect()
    }
    
    /// Convert tool definitions to OpenAI function calling format
    pub fn to_openai_functions(&self) -> Vec<Value> {
        self.definitions().iter().map(|def| {
            let mut properties = serde_json::Map::new();
            let mut required = Vec::new();
            
            for param in &def.parameters {
                let mut prop = serde_json::Map::new();
                prop.insert("type".to_string(), Value::String(param.param_type.clone()));
                prop.insert("description".to_string(), Value::String(param.description.clone()));
                properties.insert(param.name.clone(), Value::Object(prop));
                
                if param.required {
                    required.push(Value::String(param.name.clone()));
                }
            }
            
            serde_json::json!({
                "type": "function",
                "function": {
                    "name": def.name,
                    "description": def.description,
                    "parameters": {
                        "type": "object",
                        "properties": properties,
                        "required": required
                    }
                }
            })
        }).collect()
    }
    
    /// Convert tool definitions to Anthropic tool format
    pub fn to_anthropic_tools(&self) -> Vec<Value> {
        self.definitions().iter().map(|def| {
            let mut properties = serde_json::Map::new();
            let mut required = Vec::new();
            
            for param in &def.parameters {
                let mut prop = serde_json::Map::new();
                prop.insert("type".to_string(), Value::String(param.param_type.clone()));
                prop.insert("description".to_string(), Value::String(param.description.clone()));
                properties.insert(param.name.clone(), Value::Object(prop));
                
                if param.required {
                    required.push(Value::String(param.name.clone()));
                }
            }
            
            serde_json::json!({
                "name": def.name,
                "description": def.description,
                "input_schema": {
                    "type": "object",
                    "properties": properties,
                    "required": required
                }
            })
        }).collect()
    }
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Create a registry with all standard tools
pub fn create_standard_tools() -> ToolRegistry {
    create_standard_tools_with_workspace("/root/clawd")
}

/// Cron store for scheduled tasks (needs to be shared)
pub use cron::CronStore;

/// Create a registry with all standard tools and custom workspace
/// Returns (registry, cron_store, cron_user_id_ref)
pub fn create_standard_tools_with_workspace(workspace: &str) -> ToolRegistry {
    let mut registry = ToolRegistry::new();
    
    // Register exec tool
    registry.register(Arc::new(exec::ExecTool::new()));
    
    // Register file tools
    registry.register(Arc::new(file::ReadTool::new()));
    registry.register(Arc::new(file::WriteTool::new()));
    registry.register(Arc::new(file::EditTool::new()));
    
    // Register web tools (web_fetch always, web_search if API key available)
    registry.register(Arc::new(web::WebFetchTool::new()));
    
    if let Ok(brave_key) = std::env::var("BRAVE_API_KEY") {
        registry.register(Arc::new(web::WebSearchTool::new(brave_key)));
    }
    
    // Register memory tools
    registry.register(Arc::new(memory::MemorySearchTool::new(workspace)));
    registry.register(Arc::new(memory::MemoryGetTool::new(workspace)));
    registry.register(Arc::new(memory::MemoryAppendTool::new(workspace)));
    registry.register(Arc::new(memory::MemoryIndexBuildTool::new(workspace)));
    
    // Register TTS tools
    let tts_dir = std::path::Path::new(workspace).join("tts_output");
    registry.register(Arc::new(tts::TtsTool::new(tts_dir)));
    registry.register(Arc::new(tts::TtsVoicesTool::new()));
    
    // Register browser tools
    let screenshot_dir = std::path::Path::new(workspace).join("screenshots");
    registry.register(Arc::new(browser::BrowserOpenTool::new()));
    registry.register(Arc::new(browser::BrowserScreenshotTool::new(screenshot_dir)));
    registry.register(Arc::new(browser::BrowserGetTextTool::new()));
    registry.register(Arc::new(browser::BrowserClickTool::new()));
    registry.register(Arc::new(browser::BrowserTypeTool::new()));
    registry.register(Arc::new(browser::BrowserEvalTool::new()));
    registry.register(Arc::new(browser::BrowserCloseTool::new()));
    
    registry
}

/// Create tools with cron support (returns store for background task)
pub fn create_tools_with_cron(workspace: &str) -> (ToolRegistry, Arc<CronStore>, Arc<tokio::sync::RwLock<i64>>) {
    let mut registry = create_standard_tools_with_workspace(workspace);
    
    // Create shared cron store
    let cron_store = Arc::new(CronStore::new());
    
    // Register cron tools
    let cron_add = cron::CronAddTool::new(cron_store.clone());
    let user_id_ref = cron_add.user_id_ref();
    registry.register(Arc::new(cron_add));
    registry.register(Arc::new(cron::CronListTool::new(cron_store.clone(), user_id_ref.clone())));
    registry.register(Arc::new(cron::CronRemoveTool::new(cron_store.clone())));
    
    (registry, cron_store, user_id_ref)
}
