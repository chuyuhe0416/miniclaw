use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

use crate::config::Config;

use super::{
    refresh_openai_codex_token,
    refresh_google_gemini_token,
    refresh_google_antigravity_token,
};

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn needs_refresh(expires_at: Option<i64>) -> bool {
    let Some(exp) = expires_at else { return false };
    // refresh if expiring within 2 minutes
    now_ms() + 2 * 60 * 1000 >= exp
}

/// Refresh OAuth tokens if needed and persist back to secrets.toml.
///
/// This updates both in-memory `config.oauth` and the secrets file on disk.
pub async fn refresh_oauth_tokens_if_needed(config: &mut Config, secrets_path: &Path) -> Result<()> {
    let mut changed = false;

    // OpenAI Codex
    if needs_refresh(config.oauth.openai_codex_expires_at) {
        if let Some(refresh) = config.oauth.openai_codex_refresh_token.clone() {
            let t = refresh_openai_codex_token(&refresh).await.context("refresh openai codex")?;
            config.oauth.openai_codex_access_token = Some(t.access_token);
            config.oauth.openai_codex_refresh_token = Some(t.refresh_token);
            config.oauth.openai_codex_expires_at = Some(t.expires_at);
            changed = true;
        }
    }

    // Google Gemini CLI
    if needs_refresh(config.oauth.google_gemini_expires_at) {
        if let (Some(refresh), Some(project_id)) = (
            config.oauth.google_gemini_refresh_token.clone(),
            config.oauth.google_gemini_project_id.clone(),
        ) {
            let t = refresh_google_gemini_token(&refresh, &project_id)
                .await
                .context("refresh google gemini")?;
            config.oauth.google_gemini_access_token = Some(t.access_token);
            config.oauth.google_gemini_refresh_token = Some(t.refresh_token);
            config.oauth.google_gemini_expires_at = Some(t.expires_at);
            // project_id unchanged
            changed = true;
        }
    }

    // Google Antigravity
    if needs_refresh(config.oauth.google_antigravity_expires_at) {
        if let (Some(refresh), Some(project_id)) = (
            config.oauth.google_antigravity_refresh_token.clone(),
            config.oauth.google_antigravity_project_id.clone(),
        ) {
            let t = refresh_google_antigravity_token(&refresh, &project_id)
                .await
                .context("refresh google antigravity")?;
            config.oauth.google_antigravity_access_token = Some(t.access_token);
            config.oauth.google_antigravity_refresh_token = Some(t.refresh_token);
            config.oauth.google_antigravity_expires_at = Some(t.expires_at);
            changed = true;
        }
    }

    if changed {
        persist_oauth_section(secrets_path, config).await?;
    }

    Ok(())
}

async fn persist_oauth_section(secrets_path: &Path, config: &Config) -> Result<()> {
    let content = tokio::fs::read_to_string(secrets_path)
        .await
        .with_context(|| format!("read {}", secrets_path.display()))?;

    let mut value: toml::Value = toml::from_str(&content).context("parse secrets.toml")?;

    // Ensure [oauth] table exists
    if !value.get("oauth").is_some() {
        value["oauth"] = toml::Value::Table(toml::map::Map::new());
    }

    let oauth = &config.oauth;
    let tbl = value["oauth"].as_table_mut().expect("oauth is table");

    macro_rules! set_opt {
        ($k:expr, $v:expr) => {
            match $v {
                Some(v) => {
                    tbl.insert($k.to_string(), toml::Value::String(v.clone()));
                }
                None => {
                    tbl.remove($k);
                }
            }
        };
    }

    macro_rules! set_opt_i64 {
        ($k:expr, $v:expr) => {
            match $v {
                Some(v) => {
                    tbl.insert($k.to_string(), toml::Value::Integer(*v));
                }
                None => {
                    tbl.remove($k);
                }
            }
        };
    }

    set_opt!("github_copilot_token", &oauth.github_copilot_token);

    set_opt!("openai_codex_access_token", &oauth.openai_codex_access_token);
    set_opt!("openai_codex_refresh_token", &oauth.openai_codex_refresh_token);
    set_opt_i64!("openai_codex_expires_at", &oauth.openai_codex_expires_at);

    set_opt!("google_gemini_access_token", &oauth.google_gemini_access_token);
    set_opt!("google_gemini_refresh_token", &oauth.google_gemini_refresh_token);
    set_opt_i64!("google_gemini_expires_at", &oauth.google_gemini_expires_at);
    set_opt!("google_gemini_project_id", &oauth.google_gemini_project_id);
    set_opt!("google_gemini_email", &oauth.google_gemini_email);

    set_opt!("google_antigravity_access_token", &oauth.google_antigravity_access_token);
    set_opt!("google_antigravity_refresh_token", &oauth.google_antigravity_refresh_token);
    set_opt_i64!("google_antigravity_expires_at", &oauth.google_antigravity_expires_at);
    set_opt!("google_antigravity_project_id", &oauth.google_antigravity_project_id);
    set_opt!("google_antigravity_email", &oauth.google_antigravity_email);

    // Atomic write
    let out = toml::to_string_pretty(&value).context("serialize secrets.toml")?;
    let tmp = tmp_path(secrets_path);
    tokio::fs::write(&tmp, out)
        .await
        .with_context(|| format!("write {}", tmp.display()))?;
    tokio::fs::rename(&tmp, secrets_path)
        .await
        .with_context(|| format!("rename {} -> {}", tmp.display(), secrets_path.display()))?;

    Ok(())
}

fn tmp_path(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(".tmp");
    PathBuf::from(s)
}
