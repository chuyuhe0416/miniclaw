use anyhow::{anyhow, Context, Result};
use inquire::{MultiSelect, Password, Select, Text};
use std::collections::HashSet;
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

    // Provider-first flow (OpenClaw-like): select provider, then auth method per provider.
    let provider_choices = vec![
        "Telegram",
        "Anthropic",
        "OpenAI",
        "DeepSeek",
        "Gemini",
        "GitHub Copilot",
        "OpenAI Codex",
        "Google Antigravity",
        "Ollama (local)",
    ];

    let selected_providers = MultiSelect::new(
        "Select providers/channels to configure:",
        provider_choices,
    )
    .with_help_message("For each selected provider, you'll choose auth method (if applicable)")
    .prompt()?;

    let mut cfg = Config {
        workspace: workspace.to_string_lossy().to_string(),
        ..Config::default()
    };

    cfg.providers = ProvidersConfig::default();
    cfg.telegram = TelegramConfig::default();

    let mut secrets = SecretsToml::default();

    for selected in selected_providers {
        match selected {
            "Telegram" => {
                let token = Password::new("Telegram bot token (BotFather):")
                    .with_help_message("Stored in secrets.toml")
                    .prompt()?;
                secrets.telegram.bot_token = Some(token);
            }
            "Anthropic" => {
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
            "OpenAI" => {
                let method = Select::new(
                    "OpenAI auth method:",
                    vec!["API key", "OpenAI Codex OAuth"],
                )
                .with_help_message("API key => openai/* models; Codex OAuth => openai-codex/* models")
                .prompt()?;

                if method == "API key" {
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
                } else {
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
            }
            "DeepSeek" => {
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
            "Gemini" => {
                let method = Select::new(
                    "Gemini auth method:",
                    vec!["API key", "Google Gemini CLI OAuth"],
                )
                .prompt()?;

                if method == "API key" {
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
                } else {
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
            }
            "GitHub Copilot" => {
                println!("\n🔐 Starting GitHub Copilot OAuth...\n");
                match login_github_copilot(|msg| println!("  {}", msg)).await {
                    Ok(tokens) => {
                        secrets.oauth.github_copilot_token = Some(tokens.access_token);
                        cfg.providers.copilot = Some(CopilotConfig {
                            oauth_token: None, // loaded from secrets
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
            "OpenAI Codex" => {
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
            "Google Antigravity" => {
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
            "Ollama (local)" => {
                let base_url = Text::new("Ollama base URL:")
                    .with_default("http://localhost:11434")
                    .prompt()?;
                cfg.providers.ollama = Some(OllamaConfig {
                    base_url: base_url.trim().to_string(),
                });
            }
            _ => {}
        }
    }

    // Default model selection (after provider/auth setup)
    // OpenClaw-style catalog candidates (subset aligned with currently supported MiniClaw providers).
    let mut model_candidates: Vec<String> = Vec::new();

    if cfg.providers.anthropic.is_some() {
        model_candidates.extend([
            "anthropic/claude-opus-4-6",
            "anthropic/claude-sonnet-4-20250514",
            "anthropic/claude-3-5-sonnet-20241022",
        ].into_iter().map(String::from));
    }

    if cfg.providers.openai.is_some() {
        model_candidates.extend([
            "openai/gpt-5.3-codex",
            "openai/gpt-5.2",
            "openai/gpt-5.1-codex",
            "openai/gpt-4o",
            "openai/gpt-4o-mini",
        ].into_iter().map(String::from));
    }

    if cfg.providers.deepseek.is_some() {
        model_candidates.extend([
            "deepseek/deepseek-chat",
            "deepseek/deepseek-reasoner",
        ].into_iter().map(String::from));
    }

    if cfg.providers.gemini.is_some() || secrets.oauth.google_gemini_access_token.is_some() {
        model_candidates.extend([
            "gemini/gemini-3-pro",
            "gemini/gemini-2.5-pro",
            "gemini/gemini-2.5-flash",
        ].into_iter().map(String::from));
    }

    if cfg.providers.ollama.is_some() {
        model_candidates.extend([
            "ollama/llama3.3",
            "ollama/llama3.1:8b",
            "ollama/qwen2.5-coder:14b",
        ].into_iter().map(String::from));
    }

    if cfg.providers.copilot.is_some() || secrets.oauth.github_copilot_token.is_some() {
        model_candidates.extend([
            "copilot/gpt-4o",
            "copilot/claude-3.5-sonnet",
            "copilot/gemini-2.5-pro",
        ].into_iter().map(String::from));
    }

    if secrets.oauth.openai_codex_access_token.is_some() || secrets.oauth.openai_codex_refresh_token.is_some() {
        model_candidates.extend([
            "openai-codex/gpt-5.3-codex",
            "openai-codex/gpt-5.2-codex",
            "openai-codex/gpt-5.1-codex",
        ].into_iter().map(String::from));
    }

    // Always include current default as a fallback option.
    model_candidates.push(cfg.default_model.clone());

    // De-duplicate while preserving order.
    let mut seen = HashSet::new();
    model_candidates.retain(|m| seen.insert(m.clone()));

    let custom_choice = "Custom (manual input)".to_string();
    let mut model_choices = model_candidates.clone();
    model_choices.push(custom_choice.clone());

    let selected_model = Select::new("Default model:", model_choices)
        .with_help_message("Catalog-style candidates based on configured providers")
        .prompt()?;
    if selected_model == custom_choice {
        let default_model = Text::new("Default model (e.g. anthropic/claude-sonnet-4-20250514):")
            .with_default(&cfg.default_model)
            .prompt()?;
        cfg.default_model = default_model;
    } else {
        cfg.default_model = selected_model;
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
