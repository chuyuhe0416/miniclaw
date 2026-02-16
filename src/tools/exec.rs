//! Exec tool - execute shell commands

use super::{Tool, ToolDefinition, ToolParameter, ToolResult};
use anyhow::Result;
use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;
use std::process::Stdio;
use tokio::process::Command;
use tokio::time::{timeout, Duration};

pub struct ExecTool {
    default_timeout: u64,
    max_output: usize,
}

impl ExecTool {
    pub fn new() -> Self {
        Self {
            default_timeout: 60,
            max_output: 50000,  // 50KB max output
        }
    }
}

impl Default for ExecTool {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for ExecTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "exec".to_string(),
            description: "Execute shell commands. Use for running programs, scripts, or system commands.".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "command".to_string(),
                    description: "Shell command to execute".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
                ToolParameter {
                    name: "workdir".to_string(),
                    description: "Working directory (defaults to current)".to_string(),
                    param_type: "string".to_string(),
                    required: false,
                },
                ToolParameter {
                    name: "timeout".to_string(),
                    description: "Timeout in seconds (default: 60)".to_string(),
                    param_type: "number".to_string(),
                    required: false,
                },
            ],
        }
    }
    
    async fn execute(&self, params: HashMap<String, Value>) -> Result<ToolResult> {
        let command = params.get("command")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter: command"))?;
        
        let workdir = params.get("workdir")
            .and_then(|v| v.as_str());
        
        let timeout_secs = params.get("timeout")
            .and_then(|v| v.as_u64())
            .unwrap_or(self.default_timeout);
        
        tracing::info!("Executing: {}", command);
        
        let mut cmd = Command::new("bash");
        cmd.arg("-c")
            .arg(command)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        
        if let Some(dir) = workdir {
            cmd.current_dir(dir);
        }
        
        // Execute with timeout
        let result = timeout(
            Duration::from_secs(timeout_secs),
            cmd.output()
        ).await;
        
        match result {
            Ok(Ok(output)) => {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let stderr = String::from_utf8_lossy(&output.stderr);
                
                let mut combined = String::new();
                if !stdout.is_empty() {
                    combined.push_str(&stdout);
                }
                if !stderr.is_empty() {
                    if !combined.is_empty() {
                        combined.push_str("\n--- stderr ---\n");
                    }
                    combined.push_str(&stderr);
                }
                
                // Truncate if too long
                if combined.len() > self.max_output {
                    combined.truncate(self.max_output);
                    combined.push_str("\n... (output truncated)");
                }
                
                if output.status.success() {
                    Ok(ToolResult::success(combined))
                } else {
                    let exit_code = output.status.code().unwrap_or(-1);
                    Ok(ToolResult {
                        success: false,
                        output: combined,
                        error: Some(format!("Command exited with code {}", exit_code)),
                        attachment: None,
                    })
                }
            }
            Ok(Err(e)) => {
                Ok(ToolResult::error(format!("Failed to execute command: {}", e)))
            }
            Err(_) => {
                Ok(ToolResult::error(format!("Command timed out after {}s", timeout_secs)))
            }
        }
    }
}
