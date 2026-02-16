//! OpenAI Codex OAuth (PKCE + Authorization Code Flow)
//!
//! Flow:
//! 1. Generate PKCE verifier/challenge
//! 2. User opens authorization URL
//! 3. User pastes callback URL (contains code)
//! 4. Exchange code for tokens

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use url::Url;

use super::pkce::{generate_pkce, generate_state};

const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
const AUTHORIZE_URL: &str = "https://auth.openai.com/oauth/authorize";
const TOKEN_URL: &str = "https://auth.openai.com/oauth/token";
const REDIRECT_URI: &str = "http://localhost:1455/auth/callback";
const SCOPE: &str = "openid profile email offline_access";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenAICodexTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: i64, // Unix timestamp in milliseconds
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    expires_in: i64,
    #[allow(dead_code)]
    token_type: Option<String>,
}

/// Login to OpenAI Codex using PKCE + Authorization Code Flow
/// 
/// For VPS/headless environments:
/// 1. Prints authorization URL for user to open
/// 2. User completes login and copies callback URL
/// 3. User pastes callback URL
/// 4. Exchanges code for tokens
pub async fn login_openai_codex<F>(on_progress: F) -> Result<OpenAICodexTokens>
where
    F: Fn(&str),
{
    let pkce = generate_pkce();
    let state = generate_state();
    
    // Build authorization URL
    let auth_url = format!(
        "{}?response_type=code&client_id={}&redirect_uri={}&scope={}&code_challenge={}&code_challenge_method=S256&state={}&id_token_add_organizations=true&codex_cli_simplified_flow=true&originator=miniclaw",
        AUTHORIZE_URL,
        urlencoding::encode(CLIENT_ID),
        urlencoding::encode(REDIRECT_URI),
        urlencoding::encode(SCOPE),
        urlencoding::encode(&pkce.challenge),
        urlencoding::encode(&state),
    );
    
    // Show instructions
    println!();
    println!("{}", "=".repeat(60));
    println!("OpenAI Codex - OAuth Login");
    println!("{}", "=".repeat(60));
    println!();
    println!("1. Open this URL in your browser:");
    println!();
    println!("   {}", auth_url);
    println!();
    println!("2. Complete the sign-in process");
    println!();
    println!("3. Your browser will redirect to a localhost URL that won't load");
    println!();
    println!("4. Copy the ENTIRE URL from your browser's address bar");
    println!();
    println!("The URL will look like:");
    println!("http://localhost:1455/auth/callback?code=xxx&state=yyy");
    println!();
    
    // Get callback URL from user
    let callback_input = inquire::Text::new("Paste the redirect URL here:")
        .prompt()
        .context("Failed to read input")?;
    
    // Parse callback URL
    let (code, returned_state) = parse_callback_url(&callback_input, &state)?;
    
    // Verify state
    if returned_state != state {
        return Err(anyhow!("OAuth state mismatch - possible CSRF attack. Please try again."));
    }
    
    on_progress("Exchanging authorization code for tokens...");
    
    // Exchange code for tokens
    let client = reqwest::Client::new();
    let token_resp: TokenResponse = client
        .post(TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", CLIENT_ID),
            ("code", &code),
            ("code_verifier", &pkce.verifier),
            ("redirect_uri", REDIRECT_URI),
        ])
        .send()
        .await
        .context("Failed to exchange code for tokens")?
        .json()
        .await
        .context("Failed to parse token response")?;
    
    on_progress("Authorization successful!");
    
    // Calculate expiry time
    let expires_at = chrono::Utc::now().timestamp_millis() + token_resp.expires_in * 1000;
    
    Ok(OpenAICodexTokens {
        access_token: token_resp.access_token,
        refresh_token: token_resp.refresh_token,
        expires_at,
    })
}

/// Parse callback URL or raw code input
fn parse_callback_url(input: &str, expected_state: &str) -> Result<(String, String)> {
    let trimmed = input.trim();
    
    if trimmed.is_empty() {
        return Err(anyhow!("No input provided"));
    }
    
    // Try parsing as URL
    if let Ok(url) = Url::parse(trimmed) {
        let code = url
            .query_pairs()
            .find(|(k, _)| k == "code")
            .map(|(_, v)| v.to_string())
            .ok_or_else(|| anyhow!("Missing 'code' parameter in URL"))?;
        
        let state = url
            .query_pairs()
            .find(|(k, _)| k == "state")
            .map(|(_, v)| v.to_string())
            .unwrap_or_else(|| expected_state.to_string());
        
        return Ok((code, state));
    }
    
    // Not a valid URL - treat as raw code
    Ok((trimmed.to_string(), expected_state.to_string()))
}

/// Refresh OpenAI Codex access token
#[allow(dead_code)]
pub async fn refresh_openai_codex_token(refresh_token: &str) -> Result<OpenAICodexTokens> {
    let client = reqwest::Client::new();
    let token_resp: TokenResponse = client
        .post(TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", CLIENT_ID),
        ])
        .send()
        .await
        .context("Failed to refresh token")?
        .json()
        .await
        .context("Failed to parse token response")?;
    
    let expires_at = chrono::Utc::now().timestamp_millis() + token_resp.expires_in * 1000;
    
    Ok(OpenAICodexTokens {
        access_token: token_resp.access_token,
        refresh_token: token_resp.refresh_token,
        expires_at,
    })
}
