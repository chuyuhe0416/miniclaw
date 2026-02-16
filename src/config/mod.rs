//! Configuration management

use anyhow::Result;
use serde::{Deserialize, Serialize};

mod secrets_oauth;
pub use secrets_oauth::SecretsOauth;
use std::collections::HashMap;
use std::path::Path;

/// Main configuration structure
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Default model to use (e.g., "anthropic/claude-sonnet-4-20250514")
    #[serde(default = "default_model")]
    pub default_model: String,
    
    /// AI provider configurations
    #[serde(default)]
    pub providers: ProvidersConfig,
    
    /// Telegram bot configuration
    #[serde(default)]
    pub telegram: TelegramConfig,
    
    /// Session configuration
    #[serde(default)]
    pub session: SessionConfig,

    /// OAuth credentials loaded from secrets.toml ([oauth])
    ///
    /// These are runtime-only secrets, not normally written to config.toml.
    #[serde(default, skip_serializing_if = "SecretsOauth::is_empty")]
    pub oauth: SecretsOauth,
    
    /// System prompt (can be overridden by workspace files)
    #[serde(default)]
    pub system_prompt: Option<String>,
    
    /// Allowed user IDs (empty = allow all)
    #[serde(default)]
    pub allowed_users: Vec<i64>,
    
    /// Workspace directory (for SOUL.md, AGENTS.md, etc.)
    #[serde(default = "default_workspace")]
    pub workspace: String,
}

fn default_model() -> String {
    "anthropic/claude-sonnet-4-20250514".to_string()
}

fn default_workspace() -> String {
    // Default workspace is ~/.miniclaw
    let home = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    home.join(".miniclaw").to_string_lossy().to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProvidersConfig {
    #[serde(default)]
    pub anthropic: Option<AnthropicConfig>,
    
    #[serde(default)]
    pub openai: Option<OpenAIConfig>,
    
    #[serde(default)]
    pub deepseek: Option<DeepSeekConfig>,
    
    #[serde(default)]
    pub gemini: Option<GeminiConfig>,
    
    #[serde(default)]
    pub ollama: Option<OllamaConfig>,
    
    #[serde(default)]
    pub copilot: Option<CopilotConfig>,
    
    /// Custom OpenAI-compatible endpoints
    #[serde(default)]
    pub custom: HashMap<String, CustomProviderConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnthropicConfig {
    /// Stored in secrets.toml (or env). Optional in config.toml.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenAIConfig {
    /// Stored in secrets.toml (or env). Optional in config.toml.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepSeekConfig {
    /// Stored in secrets.toml (or env). Optional in config.toml.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeminiConfig {
    /// Stored in secrets.toml (or env). Optional in config.toml.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OllamaConfig {
    #[serde(default = "default_ollama_url")]
    pub base_url: String,
}

fn default_ollama_url() -> String {
    "http://localhost:11434".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CopilotConfig {
    /// GitHub OAuth token (from `gh auth token` or VS Code)
    #[serde(default)]
    pub oauth_token: Option<String>,
    /// Use clawdbot's stored token instead
    #[serde(default)]
    pub use_clawdbot_token: bool,
    #[serde(default)]
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomProviderConfig {
    /// Stored in secrets.toml (or env). Optional in config.toml.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    pub base_url: String,
    /// Model prefix for matching (e.g., "groq" matches "groq/llama-3")
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_prefix: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TelegramConfig {
    /// Bot token from @BotFather (usually stored in secrets.toml)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionConfig {
    /// Maximum messages to keep in history per session
    #[serde(default = "default_max_history")]
    pub max_history: usize,
    
    /// Session timeout in seconds (0 = never expire)
    #[serde(default)]
    pub timeout_seconds: u64,
}

fn default_max_history() -> usize {
    50
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            max_history: default_max_history(),
            timeout_seconds: 0,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            default_model: default_model(),
            providers: ProvidersConfig::default(),
            telegram: TelegramConfig::default(),
            session: SessionConfig::default(),
            oauth: SecretsOauth::default(),
            system_prompt: None,
            allowed_users: Vec::new(),
            workspace: default_workspace(),
        }
    }
}

impl Config {
    /// Load config from file
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if !path.exists() {
            return Ok(Self::default());
        }
        
        let content = std::fs::read_to_string(path)?;
        let config: Config = toml::from_str(&content)?;
        Ok(config)
    }
    
    /// Save config to file
    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let content = toml::to_string_pretty(self)?;
        std::fs::write(path, content)?;
        Ok(())
    }
    
    /// Load from environment variables (fallback)
    pub fn from_env() -> Self {
        let mut config = Self::default();
        
        if let Ok(key) = std::env::var("ANTHROPIC_API_KEY") {
            config.providers.anthropic = Some(AnthropicConfig {
                api_key: Some(key),
                base_url: std::env::var("ANTHROPIC_BASE_URL").ok(),
            });
        }
        
        if let Ok(key) = std::env::var("OPENAI_API_KEY") {
            config.providers.openai = Some(OpenAIConfig {
                api_key: Some(key),
                base_url: std::env::var("OPENAI_BASE_URL").ok(),
            });
        }
        
        if let Ok(key) = std::env::var("DEEPSEEK_API_KEY") {
            config.providers.deepseek = Some(DeepSeekConfig {
                api_key: Some(key),
                base_url: std::env::var("DEEPSEEK_BASE_URL").ok(),
            });
        }
        
        if let Ok(key) = std::env::var("GEMINI_API_KEY") {
            config.providers.gemini = Some(GeminiConfig {
                api_key: Some(key),
                base_url: std::env::var("GEMINI_BASE_URL").ok(),
            });
        }
        
        if let Ok(url) = std::env::var("OLLAMA_BASE_URL") {
            config.providers.ollama = Some(OllamaConfig { base_url: url });
        }
        
        if let Ok(token) = std::env::var("GITHUB_COPILOT_TOKEN") {
            config.providers.copilot = Some(CopilotConfig {
                oauth_token: Some(token),
                use_clawdbot_token: false,
                base_url: std::env::var("GITHUB_COPILOT_BASE_URL").ok(),
            });
        } else if std::path::Path::new(&dirs::home_dir().unwrap_or_default().join(".clawdbot/credentials/github-copilot.token.json")).exists() {
            // Auto-detect clawdbot token
            config.providers.copilot = Some(CopilotConfig {
                oauth_token: None,
                use_clawdbot_token: true,
                base_url: None,
            });
        }
        
        if let Ok(token) = std::env::var("TELEGRAM_BOT_TOKEN") {
            config.telegram.bot_token = Some(token);
        }
        
        if let Ok(model) = std::env::var("DEFAULT_MODEL") {
            config.default_model = model;
        }
        
        config
    }
    
    /// Merge file config with secrets.toml (same directory) and env overrides
    pub fn load_with_env(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let mut config = Self::load(path)?;

        // Load secrets.toml (if present) from the same directory as config
        if let Some(parent) = path.parent() {
            let secrets_path = parent.join("secrets.toml");
            if secrets_path.exists() {
                let content = std::fs::read_to_string(&secrets_path)?;
                let secrets: SecretsToml = toml::from_str(&content)?;
                secrets.apply_to(&mut config);
            }
        }

        // Env overrides file+secrets
        let env_config = Self::from_env();
        if env_config.providers.anthropic.is_some() {
            config.providers.anthropic = env_config.providers.anthropic;
        }
        if env_config.providers.openai.is_some() {
            config.providers.openai = env_config.providers.openai;
        }
        if env_config.providers.deepseek.is_some() {
            config.providers.deepseek = env_config.providers.deepseek;
        }
        if env_config.providers.gemini.is_some() {
            config.providers.gemini = env_config.providers.gemini;
        }
        if env_config.providers.ollama.is_some() {
            config.providers.ollama = env_config.providers.ollama;
        }
        if env_config.providers.copilot.is_some() {
            config.providers.copilot = env_config.providers.copilot;
        }
        if env_config.telegram.bot_token.is_some() {
            config.telegram.bot_token = env_config.telegram.bot_token;
        }

        Ok(config)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SecretsToml {
    #[serde(default)]
    telegram: TelegramConfig,
    #[serde(default)]
    providers: SecretsProviders,
    #[serde(default)]
    oauth: SecretsOauth,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SecretsProviders {
    #[serde(default)]
    anthropic_api_key: Option<String>,
    #[serde(default)]
    openai_api_key: Option<String>,
    #[serde(default)]
    deepseek_api_key: Option<String>,
    #[serde(default)]
    gemini_api_key: Option<String>,
    #[serde(default)]
    copilot_oauth_token: Option<String>,
}

impl SecretsToml {
    pub fn apply_to(&self, cfg: &mut Config) {
        if cfg.telegram.bot_token.is_none() {
            cfg.telegram.bot_token = self.telegram.bot_token.clone();
        }

        if let Some(key) = &self.providers.anthropic_api_key {
            let entry = cfg.providers.anthropic.get_or_insert(AnthropicConfig {
                api_key: None,
                base_url: None,
            });
            if entry.api_key.is_none() {
                entry.api_key = Some(key.clone());
            }
        }

        if let Some(key) = &self.providers.openai_api_key {
            let entry = cfg.providers.openai.get_or_insert(OpenAIConfig {
                api_key: None,
                base_url: None,
            });
            if entry.api_key.is_none() {
                entry.api_key = Some(key.clone());
            }
        }

        if let Some(key) = &self.providers.deepseek_api_key {
            let entry = cfg.providers.deepseek.get_or_insert(DeepSeekConfig {
                api_key: None,
                base_url: None,
            });
            if entry.api_key.is_none() {
                entry.api_key = Some(key.clone());
            }
        }

        if let Some(key) = &self.providers.gemini_api_key {
            let entry = cfg.providers.gemini.get_or_insert(GeminiConfig {
                api_key: None,
                base_url: None,
            });
            if entry.api_key.is_none() {
                entry.api_key = Some(key.clone());
            }
        }

        if let Some(token) = &self.providers.copilot_oauth_token {
            let entry = cfg.providers.copilot.get_or_insert(CopilotConfig {
                oauth_token: None,
                use_clawdbot_token: false,
                base_url: None,
            });
            if entry.oauth_token.is_none() {
                entry.oauth_token = Some(token.clone());
                entry.use_clawdbot_token = false;
            }
        }

        // OAuth section (runtime-only secrets)
        if cfg.oauth.is_empty() {
            cfg.oauth = self.oauth.clone();
        }
    }
}
