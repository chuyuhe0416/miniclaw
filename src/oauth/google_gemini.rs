//! Google Gemini CLI OAuth (PKCE + Authorization Code Flow)
//!
//! For standard Gemini models (gemini-2.0-flash, gemini-2.5-*, gemini-3-*)
//!
//! Flow:
//! 1. Generate PKCE verifier/challenge
//! 2. User opens authorization URL (Google OAuth)
//! 3. User pastes callback URL (contains code)
//! 4. Exchange code for tokens
//! 5. Discover/provision Cloud Code Assist project

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use url::Url;

use super::pkce::{generate_pkce, generate_state};

// Decoded from base64 to match Clawdbot
const CLIENT_ID: &str = "681255809395-oo8ft2oprdrnp9e3aqf6av3hmdib135j.apps.googleusercontent.com";
const CLIENT_SECRET: &str = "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";
const REDIRECT_URI: &str = "http://localhost:8085/oauth2callback";
const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const CODE_ASSIST_ENDPOINT: &str = "https://cloudcode-pa.googleapis.com";

const SCOPES: &[&str] = &[
    "https://www.googleapis.com/auth/cloud-platform",
    "https://www.googleapis.com/auth/userinfo.email",
    "https://www.googleapis.com/auth/userinfo.profile",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleGeminiTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: i64, // Unix timestamp in milliseconds
    pub project_id: String,
    pub email: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: i64,
}

#[derive(Debug, Deserialize)]
struct UserInfoResponse {
    email: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoadCodeAssistResponse {
    cloudaicompanion_project: Option<serde_json::Value>,
}

/// Login to Google Gemini CLI using PKCE + Authorization Code Flow
pub async fn login_google_gemini<F>(on_progress: F) -> Result<GoogleGeminiTokens>
where
    F: Fn(&str),
{
    let pkce = generate_pkce();
    let state = generate_state();
    
    let scope = SCOPES.join(" ");
    
    // Build authorization URL
    let auth_url = format!(
        "{}?client_id={}&response_type=code&redirect_uri={}&scope={}&code_challenge={}&code_challenge_method=S256&state={}&access_type=offline&prompt=consent",
        AUTH_URL,
        urlencoding::encode(CLIENT_ID),
        urlencoding::encode(REDIRECT_URI),
        urlencoding::encode(&scope),
        urlencoding::encode(&pkce.challenge),
        urlencoding::encode(&state),
    );
    
    // Show instructions
    println!();
    println!("{}", "=".repeat(60));
    println!("Google Gemini CLI - OAuth Login");
    println!("{}", "=".repeat(60));
    println!();
    println!("1. Open this URL in your browser:");
    println!();
    println!("   {}", auth_url);
    println!();
    println!("2. Sign in with your Google account");
    println!();
    println!("3. Your browser will redirect to a localhost URL that won't load");
    println!();
    println!("4. Copy the ENTIRE URL from your browser's address bar");
    println!();
    println!("The URL will look like:");
    println!("http://localhost:8085/oauth2callback?code=xxx&state=yyy");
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
            ("client_id", CLIENT_ID),
            ("client_secret", CLIENT_SECRET),
            ("code", code.as_str()),
            ("code_verifier", pkce.verifier.as_str()),
            ("redirect_uri", REDIRECT_URI),
            ("grant_type", "authorization_code"),
        ])
        .send()
        .await
        .context("Failed to exchange code for tokens")?
        .json()
        .await
        .context("Failed to parse token response")?;
    
    let refresh_token = token_resp
        .refresh_token
        .ok_or_else(|| anyhow!("No refresh token received. Please try again."))?;
    
    // Get user email
    on_progress("Fetching user info...");
    let email = get_user_email(&client, &token_resp.access_token).await.ok();
    
    // Discover/provision project
    on_progress("Checking for Cloud Code Assist project...");
    let project_id = discover_project(&client, &token_resp.access_token, &on_progress).await?;
    
    on_progress("Authorization successful!");
    
    let expires_at = chrono::Utc::now().timestamp_millis() + token_resp.expires_in * 1000 - 5 * 60 * 1000;
    
    Ok(GoogleGeminiTokens {
        access_token: token_resp.access_token,
        refresh_token,
        expires_at,
        project_id,
        email,
    })
}

/// Parse callback URL
fn parse_callback_url(input: &str, expected_state: &str) -> Result<(String, String)> {
    let trimmed = input.trim();
    
    if trimmed.is_empty() {
        return Err(anyhow!("No input provided"));
    }
    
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
    
    Ok((trimmed.to_string(), expected_state.to_string()))
}

/// Get user email from access token
async fn get_user_email(client: &reqwest::Client, access_token: &str) -> Result<String> {
    let resp: UserInfoResponse = client
        .get("https://www.googleapis.com/oauth2/v1/userinfo?alt=json")
        .header("Authorization", format!("Bearer {}", access_token))
        .send()
        .await?
        .json()
        .await?;
    
    resp.email.ok_or_else(|| anyhow!("No email in response"))
}

/// Discover or provision a Cloud Code Assist project
async fn discover_project<F>(client: &reqwest::Client, access_token: &str, on_progress: &F) -> Result<String>
where
    F: Fn(&str),
{
    let body = serde_json::json!({
        "metadata": {
            "ideType": "IDE_UNSPECIFIED",
            "platform": "PLATFORM_UNSPECIFIED",
            "pluginType": "GEMINI"
        }
    });
    
    let resp = client
        .post(format!("{}/v1internal:loadCodeAssist", CODE_ASSIST_ENDPOINT))
        .header("Authorization", format!("Bearer {}", access_token))
        .header("Content-Type", "application/json")
        .header("User-Agent", "google-api-nodejs-client/9.15.1")
        .header("X-Goog-Api-Client", "gl-node/22.17.0")
        .json(&body)
        .send()
        .await
        .context("Failed to load Code Assist")?;
    
    if resp.status().is_success() {
        let data: LoadCodeAssistResponse = resp.json().await?;
        
        if let Some(project) = data.cloudaicompanion_project {
            // Handle both string and object formats
            if let Some(s) = project.as_str() {
                if !s.is_empty() {
                    return Ok(s.to_string());
                }
            }
            if let Some(obj) = project.as_object() {
                if let Some(id) = obj.get("id").and_then(|v| v.as_str()) {
                    return Ok(id.to_string());
                }
            }
        }
    }
    
    // Return a default/fallback project
    on_progress("Using default project...");
    Ok("rising-fact-p41fc".to_string())
}

/// Refresh Google Gemini token
#[allow(dead_code)]
pub async fn refresh_google_gemini_token(refresh_token: &str, project_id: &str) -> Result<GoogleGeminiTokens> {
    let client = reqwest::Client::new();
    let token_resp: TokenResponse = client
        .post(TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .form(&[
            ("client_id", CLIENT_ID),
            ("client_secret", CLIENT_SECRET),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await
        .context("Failed to refresh token")?
        .json()
        .await
        .context("Failed to parse token response")?;
    
    let expires_at = chrono::Utc::now().timestamp_millis() + token_resp.expires_in * 1000 - 5 * 60 * 1000;
    
    Ok(GoogleGeminiTokens {
        access_token: token_resp.access_token,
        refresh_token: token_resp.refresh_token.unwrap_or_else(|| refresh_token.to_string()),
        expires_at,
        project_id: project_id.to_string(),
        email: None,
    })
}
