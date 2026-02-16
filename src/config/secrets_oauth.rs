use serde::{Deserialize, Serialize};

/// OAuth credentials stored in secrets.toml under [oauth]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SecretsOauth {
    // GitHub Copilot (token)
    #[serde(default)]
    pub github_copilot_token: Option<String>,

    // OpenAI Codex (ChatGPT OAuth)
    #[serde(default)]
    pub openai_codex_access_token: Option<String>,
    #[serde(default)]
    pub openai_codex_refresh_token: Option<String>,
    #[serde(default)]
    pub openai_codex_expires_at: Option<i64>,

    // Google Gemini CLI
    #[serde(default)]
    pub google_gemini_access_token: Option<String>,
    #[serde(default)]
    pub google_gemini_refresh_token: Option<String>,
    #[serde(default)]
    pub google_gemini_expires_at: Option<i64>,
    #[serde(default)]
    pub google_gemini_project_id: Option<String>,
    #[serde(default)]
    pub google_gemini_email: Option<String>,

    // Google Antigravity
    #[serde(default)]
    pub google_antigravity_access_token: Option<String>,
    #[serde(default)]
    pub google_antigravity_refresh_token: Option<String>,
    #[serde(default)]
    pub google_antigravity_expires_at: Option<i64>,
    #[serde(default)]
    pub google_antigravity_project_id: Option<String>,
    #[serde(default)]
    pub google_antigravity_email: Option<String>,
}

impl SecretsOauth {
    pub fn is_empty(&self) -> bool {
        self.github_copilot_token.is_none()
            && self.openai_codex_access_token.is_none()
            && self.openai_codex_refresh_token.is_none()
            && self.openai_codex_expires_at.is_none()
            && self.google_gemini_access_token.is_none()
            && self.google_gemini_refresh_token.is_none()
            && self.google_gemini_expires_at.is_none()
            && self.google_gemini_project_id.is_none()
            && self.google_gemini_email.is_none()
            && self.google_antigravity_access_token.is_none()
            && self.google_antigravity_refresh_token.is_none()
            && self.google_antigravity_expires_at.is_none()
            && self.google_antigravity_project_id.is_none()
            && self.google_antigravity_email.is_none()
    }
}

