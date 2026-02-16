use anyhow::{anyhow, Context, Result};
use inquire::{MultiSelect, Password, Text, Select};
use std::path::{Path, PathBuf};

use crate::config::{
    AnthropicConfig, Config, CopilotConfig, DeepSeekConfig, GeminiConfig, OllamaConfig, OpenAIConfig,
    ProvidersConfig, TelegramConfig,
};
use crate::oauth::{
    login_github_copilot, login_openai_codex, login_google_gemini, login_google_antigravity,
};

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct SecretsToml {
    #[serde(default)]
    telegram: TelegramSecrets,
    #[serde(default)]
    providers: ProviderSecrets,
    #[serde(default)]
    oauth: OAuthSecrets,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct TelegramSecrets {
    #[serde(default)]
    bot_token: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct ProviderSecrets {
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

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct OAuthSecrets {
    // GitHub Copilot
    #[serde(default)]
    github_copilot_token: Option<String>,
    
    // OpenAI Codex
    #[serde(default)]
    openai_codex_access_token: Option<String>,
    #[serde(default)]
    openai_codex_refresh_token: Option<String>,
    #[serde(default)]
    openai_codex_expires_at: Option<i64>,
    
    // Google Gemini CLI
    #[serde(default)]
    google_gemini_access_token: Option<String>,
    #[serde(default)]
    google_gemini_refresh_token: Option<String>,
    #[serde(default)]
    google_gemini_expires_at: Option<i64>,
    #[serde(default)]
    google_gemini_project_id: Option<String>,
    #[serde(default)]
    google_gemini_email: Option<String>,
    
    // Google Antigravity
    #[serde(default)]
    google_antigravity_access_token: Option<String>,
    #[serde(default)]
    google_antigravity_refresh_token: Option<String>,
    #[serde(default)]
    google_antigravity_expires_at: Option<i64>,
    #[serde(default)]
    google_antigravity_project_id: Option<String>,
    #[serde(default)]
    google_antigravity_email: Option<String>,
}

pub async fn run(workspace: PathBuf, force: bool) -> Result<()> {
    let workspace = expand_tilde(&workspace);
    tokio::fs::create_dir_all(&workspace)
        .await
        .with_context(|| format!("create workspace dir: {}", workspace.display()))?;

    let config_path = workspace.join("config.toml");
    let secrets_path = workspace.join("secrets.toml");

    if !force {
        if config_path.exists() || secrets_path.exists() {
            return Err(anyhow!(
                "Config already exists at {} (use --force to overwrite)",
                workspace.display()
            ));
        }
    }

    // Component selection
    let component_choices = vec![
        "telegram",
        "anthropic (API key)",
        "openai (API key)",
        "deepseek (API key)", 
        "gemini (API key)",
        "ollama (local)",
    ];

    let selected_components = MultiSelect::new(
        "Select components to configure (API keys):",
        component_choices,
    )
    .prompt()?;

    // OAuth provider selection
    let oauth_choices = vec![
        "GitHub Copilot (Device Code - free GPT-4o, Claude, Gemini)",
        "OpenAI Codex (OAuth - ChatGPT account, GPT-4o free)",
        "Google Gemini CLI (OAuth - Gemini 2.5/3 free)",
        "Google Antigravity (OAuth - Gemini 3, Claude via Google)",
    ];
    
    let selected_oauth = MultiSelect::new(
        "Select OAuth providers to configure (free tiers):",
        oauth_choices,
    )
    .with_help_message("These use OAuth login - no API keys needed")
    .prompt()?;

    let mut cfg = Config {
        workspace: workspace.to_string_lossy().to_string(),
        ..Config::default()
    };

    cfg.providers = ProvidersConfig::default();
    cfg.telegram = TelegramConfig::default();

    // Default model prompt
    let default_model = Text::new("Default model (e.g. anthropic/claude-sonnet-4-20250514):")
        .with_default(&cfg.default_model)
        .prompt()?;
    cfg.default_model = default_model;

    let mut secrets = SecretsToml::default();

    // === Traditional API key configuration ===
    
    if selected_components.iter().any(|s| s.contains("telegram")) {
        let token = Password::new("Telegram bot token (BotFather):")
            .with_help_message("Stored in secrets.toml")
            .prompt()?;
        secrets.telegram.bot_token = Some(token);
    }

    if selected_components.iter().any(|s| s.contains("anthropic")) {
        let key = Password::new("Anthropic API key:").prompt()?;
        let base_url = Text::new("Anthropic base URL (optional):")
            .with_default("")
            .prompt()?;

        cfg.providers.anthropic = Some(AnthropicConfig {
            api_key: None,
            base_url: if base_url.trim().is_empty() {
                None
            } else {
                Some(base_url.trim().to_string())
            },
        });
        secrets.providers.anthropic_api_key = Some(key);
    }

    if selected_components.iter().any(|s| s.starts_with("openai")) {
        let key = Password::new("OpenAI API key:").prompt()?;
        let base_url = Text::new("OpenAI base URL (optional):")
            .with_default("")
            .prompt()?;
        cfg.providers.openai = Some(OpenAIConfig {
            api_key: None,
            base_url: if base_url.trim().is_empty() {
                None
            } else {
                Some(base_url.trim().to_string())
            },
        });
        secrets.providers.openai_api_key = Some(key);
    }

    if selected_components.iter().any(|s| s.contains("deepseek")) {
        let key = Password::new("DeepSeek API key:").prompt()?;
        let base_url = Text::new("DeepSeek base URL (optional):")
            .with_default("")
            .prompt()?;
        cfg.providers.deepseek = Some(DeepSeekConfig {
            api_key: None,
            base_url: if base_url.trim().is_empty() {
                None
            } else {
                Some(base_url.trim().to_string())
            },
        });
        secrets.providers.deepseek_api_key = Some(key);
    }

    if selected_components.iter().any(|s| s.starts_with("gemini")) {
        let key = Password::new("Gemini API key:").prompt()?;
        let base_url = Text::new("Gemini base URL (optional):")
            .with_default("")
            .prompt()?;
        cfg.providers.gemini = Some(GeminiConfig {
            api_key: None,
            base_url: if base_url.trim().is_empty() {
                None
            } else {
                Some(base_url.trim().to_string())
            },
        });
        secrets.providers.gemini_api_key = Some(key);
    }

    if selected_components.iter().any(|s| s.contains("ollama")) {
        let base_url = Text::new("Ollama base URL:")
            .with_default("http://localhost:11434")
            .prompt()?;
        cfg.providers.ollama = Some(OllamaConfig {
            base_url: base_url.trim().to_string(),
        });
    }

    // === OAuth provider configuration ===
    
    // GitHub Copilot (Device Code Flow)
    if selected_oauth.iter().any(|s| s.contains("GitHub Copilot")) {
        println!("\n🔐 Starting GitHub Copilot OAuth...\n");
        
        match login_github_copilot(|msg| println!("  {}", msg)).await {
            Ok(tokens) => {
                secrets.oauth.github_copilot_token = Some(tokens.access_token);
                cfg.providers.copilot = Some(CopilotConfig {
                    oauth_token: None, // Will be loaded from secrets
                    use_clawdbot_token: false,
                    base_url: None,
                });
                println!("✅ GitHub Copilot configured successfully!\n");
            }
            Err(e) => {
                println!("❌ GitHub Copilot OAuth failed: {}\n", e);
            }
        }
    }
    
    // OpenAI Codex (PKCE + Auth Code)
    if selected_oauth.iter().any(|s| s.contains("OpenAI Codex")) {
        println!("\n🔐 Starting OpenAI Codex OAuth...\n");
        
        match login_openai_codex(|msg| println!("  {}", msg)).await {
            Ok(tokens) => {
                secrets.oauth.openai_codex_access_token = Some(tokens.access_token);
                secrets.oauth.openai_codex_refresh_token = Some(tokens.refresh_token);
                secrets.oauth.openai_codex_expires_at = Some(tokens.expires_at);
                println!("✅ OpenAI Codex configured successfully!\n");
            }
            Err(e) => {
                println!("❌ OpenAI Codex OAuth failed: {}\n", e);
            }
        }
    }
    
    // Google Gemini CLI (PKCE + Auth Code)
    if selected_oauth.iter().any(|s| s.contains("Google Gemini CLI")) {
        println!("\n🔐 Starting Google Gemini CLI OAuth...\n");
        
        match login_google_gemini(|msg| println!("  {}", msg)).await {
            Ok(tokens) => {
                secrets.oauth.google_gemini_access_token = Some(tokens.access_token);
                secrets.oauth.google_gemini_refresh_token = Some(tokens.refresh_token);
                secrets.oauth.google_gemini_expires_at = Some(tokens.expires_at);
                secrets.oauth.google_gemini_project_id = Some(tokens.project_id);
                secrets.oauth.google_gemini_email = tokens.email;
                println!("✅ Google Gemini CLI configured successfully!\n");
            }
            Err(e) => {
                println!("❌ Google Gemini CLI OAuth failed: {}\n", e);
            }
        }
    }
    
    // Google Antigravity (PKCE + Auth Code)
    if selected_oauth.iter().any(|s| s.contains("Google Antigravity")) {
        println!("\n🔐 Starting Google Antigravity OAuth...\n");
        
        match login_google_antigravity(|msg| println!("  {}", msg)).await {
            Ok(tokens) => {
                secrets.oauth.google_antigravity_access_token = Some(tokens.access_token);
                secrets.oauth.google_antigravity_refresh_token = Some(tokens.refresh_token);
                secrets.oauth.google_antigravity_expires_at = Some(tokens.expires_at);
                secrets.oauth.google_antigravity_project_id = Some(tokens.project_id);
                secrets.oauth.google_antigravity_email = tokens.email;
                println!("✅ Google Antigravity configured successfully!\n");
            }
            Err(e) => {
                println!("❌ Google Antigravity OAuth failed: {}\n", e);
            }
        }
    }

    // Ensure minimal workspace structure
    tokio::fs::create_dir_all(workspace.join("memory")).await.ok();
    let memory_md = workspace.join("MEMORY.md");
    if !memory_md.exists() {
        tokio::fs::write(
            &memory_md,
            "# MEMORY.md\n\nLong-term memory for MiniClaw.\n",
        )
        .await
        .ok();
    }

    // Write config.toml (non-secret)
    cfg.save(&config_path)
        .with_context(|| format!("write {}", config_path.display()))?;

    // Write secrets.toml (secret)
    let secrets_content = toml::to_string_pretty(&secrets)?;
    tokio::fs::write(&secrets_path, secrets_content)
        .await
        .with_context(|| format!("write {}", secrets_path.display()))?;

    // chmod 600 secrets.toml
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perm = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(&secrets_path, perm)
            .with_context(|| format!("chmod 600 {}", secrets_path.display()))?;
    }

    println!("\n✅ Configuration complete!");
    println!("   Config: {}", config_path.display());
    println!("   Secrets: {}", secrets_path.display());

    Ok(())
}

fn expand_tilde(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    p.to_path_buf()
}
