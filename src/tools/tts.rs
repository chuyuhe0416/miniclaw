//! TTS (Text-to-Speech) tool using Edge TTS (free)

use super::{Tool, ToolResult, ToolDefinition, ToolParameter};
use anyhow::Result;
use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;
use std::process::Stdio;
use tokio::process::Command;
use std::path::PathBuf;

pub struct TtsTool {
    output_dir: PathBuf,
}

impl TtsTool {
    pub fn new(output_dir: impl Into<PathBuf>) -> Self {
        Self {
            output_dir: output_dir.into(),
        }
    }
}

#[async_trait]
impl Tool for TtsTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "tts".to_string(),
            description: "Convert text to speech audio file using Edge TTS".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "text".to_string(),
                    description: "Text to convert to speech".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
                ToolParameter {
                    name: "voice".to_string(),
                    description: "Voice name (default: zh-CN-XiaoxiaoNeural for Chinese, en-US-AriaNeural for English)".to_string(),
                    param_type: "string".to_string(),
                    required: false,
                },
            ],
        }
    }
    
    async fn execute(&self, args: HashMap<String, Value>) -> Result<ToolResult> {
        let text = args.get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing text parameter"))?;
        
        // Auto-detect language for default voice
        let is_chinese = text.chars().any(|c| c >= '\u{4e00}' && c <= '\u{9fff}');
        let default_voice = if is_chinese {
            "zh-CN-XiaoxiaoNeural"
        } else {
            "en-US-AriaNeural"
        };
        
        let voice = args.get("voice")
            .and_then(|v| v.as_str())
            .unwrap_or(default_voice);
        
        // Create output directory if needed
        tokio::fs::create_dir_all(&self.output_dir).await?;
        
        // Generate unique filename
        let timestamp = chrono::Utc::now().timestamp_millis();
        let output_file = self.output_dir.join(format!("tts_{}.mp3", timestamp));
        
        // Check if edge-tts is available
        let edge_tts_check = Command::new("edge-tts")
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        
        if edge_tts_check.is_err() || !edge_tts_check.unwrap().success() {
            return Ok(ToolResult::error(
                "edge-tts not installed. Install with: pip install edge-tts".to_string()
            ));
        }
        
        // Run edge-tts
        let output = Command::new("edge-tts")
            .arg("--voice")
            .arg(voice)
            .arg("--text")
            .arg(text)
            .arg("--write-media")
            .arg(&output_file)
            .output()
            .await?;
        
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Ok(ToolResult::error(format!("TTS failed: {}", stderr)));
        }
        
        // Return with attachment for Telegram to send as voice
        Ok(ToolResult::success_with_attachment(
            format!("Audio generated. Voice: {}, Text: {} chars", voice, text.len()),
            output_file.display().to_string(),
            "audio/mpeg".to_string(),
        ))
    }
}

/// List available TTS voices
pub struct TtsVoicesTool;

impl TtsVoicesTool {
    pub fn new() -> Self {
        Self
    }
}

impl Default for TtsVoicesTool {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for TtsVoicesTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "tts_voices".to_string(),
            description: "List available TTS voices".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "language".to_string(),
                    description: "Filter by language code (e.g., 'zh' for Chinese, 'en' for English)".to_string(),
                    param_type: "string".to_string(),
                    required: false,
                },
            ],
        }
    }
    
    async fn execute(&self, args: HashMap<String, Value>) -> Result<ToolResult> {
        let language_filter = args.get("language")
            .and_then(|v| v.as_str());
        
        let output = Command::new("edge-tts")
            .arg("--list-voices")
            .output()
            .await?;
        
        if !output.status.success() {
            return Ok(ToolResult::error("Failed to list voices. Is edge-tts installed?".to_string()));
        }
        
        let voices = String::from_utf8_lossy(&output.stdout);
        
        // Filter if language specified
        let result = if let Some(lang) = language_filter {
            voices.lines()
                .filter(|line| line.to_lowercase().contains(&lang.to_lowercase()))
                .take(20)
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            // Show a sample
            voices.lines().take(30).collect::<Vec<_>>().join("\n")
        };
        
        Ok(ToolResult::success(result))
    }
}
