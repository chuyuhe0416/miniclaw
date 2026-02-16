//! File tools - read, write, edit files

use super::{Tool, ToolDefinition, ToolParameter, ToolResult};
use anyhow::Result;
use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use tokio::fs;

const MAX_FILE_SIZE: usize = 100 * 1024;  // 100KB

// ============ READ TOOL ============

pub struct ReadTool;

impl ReadTool {
    pub fn new() -> Self {
        Self
    }
}

impl Default for ReadTool {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for ReadTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "read".to_string(),
            description: "Read the contents of a file. Supports text files.".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "path".to_string(),
                    description: "Path to the file to read".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
                ToolParameter {
                    name: "offset".to_string(),
                    description: "Line number to start reading from (1-indexed)".to_string(),
                    param_type: "number".to_string(),
                    required: false,
                },
                ToolParameter {
                    name: "limit".to_string(),
                    description: "Maximum number of lines to read".to_string(),
                    param_type: "number".to_string(),
                    required: false,
                },
            ],
        }
    }
    
    async fn execute(&self, params: HashMap<String, Value>) -> Result<ToolResult> {
        let path = params.get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter: path"))?;
        
        let offset = params.get("offset")
            .and_then(|v| v.as_u64())
            .map(|v| v.saturating_sub(1) as usize)  // Convert to 0-indexed
            .unwrap_or(0);
        
        let limit = params.get("limit")
            .and_then(|v| v.as_u64())
            .map(|v| v as usize);
        
        // Check if file exists
        if !Path::new(path).exists() {
            return Ok(ToolResult::error(format!("File not found: {}", path)));
        }
        
        // Read file
        let content = match fs::read_to_string(path).await {
            Ok(c) => c,
            Err(e) => return Ok(ToolResult::error(format!("Failed to read file: {}", e))),
        };
        
        // Apply offset and limit
        let lines: Vec<&str> = content.lines().collect();
        let total_lines = lines.len();
        
        let end = match limit {
            Some(l) => (offset + l).min(total_lines),
            None => total_lines,
        };
        
        let selected: Vec<&str> = lines[offset.min(total_lines)..end].to_vec();
        let result = selected.join("\n");
        
        // Truncate if too large
        let output = if result.len() > MAX_FILE_SIZE {
            format!("{}...\n(truncated, file too large)", &result[..MAX_FILE_SIZE])
        } else {
            result
        };
        
        let remaining = total_lines.saturating_sub(end);
        let suffix = if remaining > 0 {
            format!("\n\n[{} more lines in file. Use offset={} to continue]", remaining, end + 1)
        } else {
            String::new()
        };
        
        Ok(ToolResult::success(format!("{}{}", output, suffix)))
    }
}

// ============ WRITE TOOL ============

pub struct WriteTool;

impl WriteTool {
    pub fn new() -> Self {
        Self
    }
}

impl Default for WriteTool {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for WriteTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "write".to_string(),
            description: "Write content to a file. Creates the file if it doesn't exist, overwrites if it does. Automatically creates parent directories.".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "path".to_string(),
                    description: "Path to the file to write".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
                ToolParameter {
                    name: "content".to_string(),
                    description: "Content to write to the file".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
            ],
        }
    }
    
    async fn execute(&self, params: HashMap<String, Value>) -> Result<ToolResult> {
        let path = params.get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter: path"))?;
        
        let content = params.get("content")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter: content"))?;
        
        // Create parent directories if needed
        if let Some(parent) = Path::new(path).parent() {
            if !parent.exists() {
                if let Err(e) = fs::create_dir_all(parent).await {
                    return Ok(ToolResult::error(format!("Failed to create directory: {}", e)));
                }
            }
        }
        
        // Write file
        match fs::write(path, content).await {
            Ok(_) => {
                let bytes = content.len();
                Ok(ToolResult::success(format!("Successfully wrote {} bytes to {}", bytes, path)))
            }
            Err(e) => Ok(ToolResult::error(format!("Failed to write file: {}", e))),
        }
    }
}

// ============ EDIT TOOL ============

pub struct EditTool;

impl EditTool {
    pub fn new() -> Self {
        Self
    }
}

impl Default for EditTool {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for EditTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "edit".to_string(),
            description: "Edit a file by replacing exact text. The old_string must match exactly (including whitespace).".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "path".to_string(),
                    description: "Path to the file to edit".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
                ToolParameter {
                    name: "old_string".to_string(),
                    description: "Exact text to find and replace".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
                ToolParameter {
                    name: "new_string".to_string(),
                    description: "New text to replace the old text with".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
            ],
        }
    }
    
    async fn execute(&self, params: HashMap<String, Value>) -> Result<ToolResult> {
        let path = params.get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter: path"))?;
        
        let old_string = params.get("old_string")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter: old_string"))?;
        
        let new_string = params.get("new_string")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter: new_string"))?;
        
        // Check if file exists
        if !Path::new(path).exists() {
            return Ok(ToolResult::error(format!("File not found: {}", path)));
        }
        
        // Read current content
        let content = match fs::read_to_string(path).await {
            Ok(c) => c,
            Err(e) => return Ok(ToolResult::error(format!("Failed to read file: {}", e))),
        };
        
        // Check if old_string exists
        if !content.contains(old_string) {
            return Ok(ToolResult::error("old_string not found in file. Make sure it matches exactly, including whitespace."));
        }
        
        // Count occurrences
        let count = content.matches(old_string).count();
        if count > 1 {
            return Ok(ToolResult::error(format!(
                "old_string found {} times. Please provide a more specific string to ensure only one match.",
                count
            )));
        }
        
        // Replace and write
        let new_content = content.replace(old_string, new_string);
        
        match fs::write(path, &new_content).await {
            Ok(_) => Ok(ToolResult::success(format!("Successfully replaced text in {}", path))),
            Err(e) => Ok(ToolResult::error(format!("Failed to write file: {}", e))),
        }
    }
}
