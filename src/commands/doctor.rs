use anyhow::{anyhow, Context, Result};
use std::path::{Path, PathBuf};

use crate::config::Config;

pub async fn run(config_path: PathBuf, workspace_override: Option<PathBuf>) -> Result<()> {
    let config_path = expand_tilde(&config_path);

    let cfg = Config::load_with_env(&config_path)
        .with_context(|| format!("load config: {}", config_path.display()))?;

    let workspace = workspace_override
        .map(|p| expand_tilde(&p))
        .unwrap_or_else(|| PathBuf::from(&cfg.workspace));

    // Basic checks
    tokio::fs::create_dir_all(&workspace)
        .await
        .with_context(|| format!("workspace create: {}", workspace.display()))?;

    // Check secrets permissions
    let secrets_path = config_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("secrets.toml");

    if secrets_path.exists() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&secrets_path)?.permissions().mode() & 0o777;
            if mode != 0o600 {
                return Err(anyhow!(
                    "{} has permissions {:o}, expected 600",
                    secrets_path.display(),
                    mode
                ));
            }
        }
    }

    // Check MEMORY.md writable
    let memory_dir = workspace.join("memory");
    tokio::fs::create_dir_all(&memory_dir).await.ok();

    let test_path = workspace.join(".doctor_write_test");
    tokio::fs::write(&test_path, b"ok")
        .await
        .with_context(|| format!("write test file in {}", workspace.display()))?;
    let _ = tokio::fs::remove_file(&test_path).await;

    // Check bot token present
    if cfg.telegram.bot_token.as_deref().unwrap_or("").is_empty() {
        return Err(anyhow!("telegram.bot_token missing (set in secrets.toml or TELEGRAM_BOT_TOKEN)"));
    }

    // Check providers
    let mut providers_ok = 0;
    if cfg.providers.anthropic.as_ref().and_then(|p| p.api_key.as_ref()).is_some() {
        providers_ok += 1;
    }
    if cfg.providers.openai.as_ref().and_then(|p| p.api_key.as_ref()).is_some() {
        providers_ok += 1;
    }
    if cfg.providers.deepseek.as_ref().and_then(|p| p.api_key.as_ref()).is_some() {
        providers_ok += 1;
    }
    if cfg.providers.gemini.as_ref().and_then(|p| p.api_key.as_ref()).is_some() {
        providers_ok += 1;
    }
    if cfg.providers.ollama.is_some() {
        providers_ok += 1;
    }
    if cfg.oauth.openai_codex_refresh_token.is_some() {
        providers_ok += 1;
    }
    if cfg.oauth.google_gemini_refresh_token.is_some() {
        providers_ok += 1;
    }
    if cfg.oauth.github_copilot_token.is_some() {
        providers_ok += 1;
    }

    if providers_ok == 0 {
        return Err(anyhow!("no AI providers configured (set at least one key, oauth login, or enable ollama)"));
    }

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
