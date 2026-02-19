use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::cli::AuthCommands;
use crate::oauth::{
    login_github_copilot, login_google_gemini, login_openai_codex,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SecretsToml {
    #[serde(default)]
    oauth: OAuthSecrets,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct OAuthSecrets {
    #[serde(default)]
    github_copilot_token: Option<String>,

    #[serde(default)]
    openai_codex_access_token: Option<String>,
    #[serde(default)]
    openai_codex_refresh_token: Option<String>,
    #[serde(default)]
    openai_codex_expires_at: Option<i64>,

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
}

pub async fn run(config_path: PathBuf, command: AuthCommands) -> Result<()> {
    let config_path = expand_tilde(&config_path);
    let config_dir = config_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    tokio::fs::create_dir_all(&config_dir).await.ok();
    let secrets_path = config_dir.join("secrets.toml");

    let mut secrets = load_or_default(&secrets_path).await?;

    match command {
        AuthCommands::Login { provider } => {
            let p = normalize_provider(&provider)?;
            match p {
                Provider::OpenAICodex => {
                    println!("\n🔐 Starting OpenAI Codex OAuth...\n");
                    let tokens = login_openai_codex(|msg| println!("  {}", msg)).await?;
                    secrets.oauth.openai_codex_access_token = Some(tokens.access_token);
                    secrets.oauth.openai_codex_refresh_token = Some(tokens.refresh_token);
                    secrets.oauth.openai_codex_expires_at = Some(tokens.expires_at);
                    println!("✅ OpenAI Codex OAuth configured.");
                }
                Provider::GeminiCli => {
                    println!("\n🔐 Starting Google Gemini CLI OAuth...\n");
                    let tokens = login_google_gemini(|msg| println!("  {}", msg)).await?;
                    secrets.oauth.google_gemini_access_token = Some(tokens.access_token);
                    secrets.oauth.google_gemini_refresh_token = Some(tokens.refresh_token);
                    secrets.oauth.google_gemini_expires_at = Some(tokens.expires_at);
                    secrets.oauth.google_gemini_project_id = Some(tokens.project_id);
                    secrets.oauth.google_gemini_email = tokens.email;
                    println!("✅ Google Gemini CLI OAuth configured.");
                }
                Provider::GithubCopilot => {
                    println!("\n🔐 Starting GitHub Copilot OAuth (Device Code)...\n");
                    let tokens = login_github_copilot(|msg| println!("  {}", msg)).await?;
                    secrets.oauth.github_copilot_token = Some(tokens.access_token);
                    println!("✅ GitHub Copilot OAuth configured.");
                }
            }

            save_secrets(&secrets_path, &secrets).await?;
            println!("📁 Saved: {}", secrets_path.display());
        }
        AuthCommands::Status => {
            print_status(&secrets);
        }
        AuthCommands::Logout { provider } => {
            let p = normalize_provider(&provider)?;
            match p {
                Provider::OpenAICodex => {
                    secrets.oauth.openai_codex_access_token = None;
                    secrets.oauth.openai_codex_refresh_token = None;
                    secrets.oauth.openai_codex_expires_at = None;
                    println!("✅ Logged out: openai-codex");
                }
                Provider::GeminiCli => {
                    secrets.oauth.google_gemini_access_token = None;
                    secrets.oauth.google_gemini_refresh_token = None;
                    secrets.oauth.google_gemini_expires_at = None;
                    secrets.oauth.google_gemini_project_id = None;
                    secrets.oauth.google_gemini_email = None;
                    println!("✅ Logged out: gemini-cli");
                }
                Provider::GithubCopilot => {
                    secrets.oauth.github_copilot_token = None;
                    println!("✅ Logged out: github-copilot");
                }
            }
            save_secrets(&secrets_path, &secrets).await?;
            println!("📁 Updated: {}", secrets_path.display());
        }
    }

    Ok(())
}

#[derive(Debug, Clone, Copy)]
enum Provider {
    OpenAICodex,
    GeminiCli,
    GithubCopilot,
}

fn normalize_provider(raw: &str) -> Result<Provider> {
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "openai-codex" | "codex" | "openai" => Ok(Provider::OpenAICodex),
        "gemini-cli" | "gemini" | "google-gemini" => Ok(Provider::GeminiCli),
        "github-copilot" | "copilot" | "github" => Ok(Provider::GithubCopilot),
        _ => Err(anyhow!(
            "Unsupported provider '{}'. Use: openai-codex | gemini-cli | github-copilot",
            raw
        )),
    }
}

async fn load_or_default(path: &Path) -> Result<SecretsToml> {
    if !path.exists() {
        return Ok(SecretsToml::default());
    }
    let content = tokio::fs::read_to_string(path)
        .await
        .with_context(|| format!("read {}", path.display()))?;
    let parsed = toml::from_str(&content).context("parse secrets.toml")?;
    Ok(parsed)
}

async fn save_secrets(path: &Path, secrets: &SecretsToml) -> Result<()> {
    let content = toml::to_string_pretty(secrets)?;
    tokio::fs::write(path, content)
        .await
        .with_context(|| format!("write {}", path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .with_context(|| format!("chmod 600 {}", path.display()))?;
    }

    Ok(())
}

fn print_status(secrets: &SecretsToml) {
    println!("OAuth status:\n");

    let codex = secrets.oauth.openai_codex_refresh_token.is_some();
    let codex_exp = secrets.oauth.openai_codex_expires_at;
    println!(
        "- openai-codex: {}{}",
        if codex { "configured" } else { "not configured" },
        codex_exp
            .map(|ts| format!(" (expires_at={})", ts))
            .unwrap_or_default()
    );

    let gemini = secrets.oauth.google_gemini_refresh_token.is_some();
    let gemini_proj = secrets.oauth.google_gemini_project_id.clone().unwrap_or_default();
    println!(
        "- gemini-cli: {}{}",
        if gemini { "configured" } else { "not configured" },
        if gemini_proj.is_empty() {
            String::new()
        } else {
            format!(" (project_id={})", gemini_proj)
        }
    );

    let copilot = secrets.oauth.github_copilot_token.is_some();
    println!(
        "- github-copilot: {}",
        if copilot { "configured" } else { "not configured" }
    );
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
