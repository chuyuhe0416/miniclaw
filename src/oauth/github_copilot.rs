//! GitHub Copilot OAuth (Device Code Flow)
//!
//! Flow:
//! 1. Request device code from GitHub
//! 2. User opens URL and enters the code
//! 3. Poll GitHub until user completes authorization
//! 4. Receive access token

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};

const CLIENT_ID: &str = "Iv1.b507a08c87ecfe98";
const DEVICE_CODE_URL: &str = "https://github.com/login/device/code";
const TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const SCOPE: &str = "read:user";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GithubCopilotTokens {
    pub access_token: String,
    pub token_type: String,
    pub scope: String,
}

#[derive(Debug, Deserialize)]
struct DeviceCodeResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    token_type: Option<String>,
    scope: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// Login to GitHub Copilot using Device Code Flow
/// 
/// This is designed for VPS/headless environments:
/// 1. Prints a URL and code for the user
/// 2. Polls GitHub until authorization is complete
pub async fn login_github_copilot<F>(on_progress: F) -> Result<GithubCopilotTokens>
where
    F: Fn(&str),
{
    let client = reqwest::Client::new();
    
    // Step 1: Request device code
    on_progress("Requesting device code from GitHub...");
    
    let device_resp: DeviceCodeResponse = client
        .post(DEVICE_CODE_URL)
        .header("Accept", "application/json")
        .form(&[
            ("client_id", CLIENT_ID),
            ("scope", SCOPE),
        ])
        .send()
        .await
        .context("Failed to request device code")?
        .json()
        .await
        .context("Failed to parse device code response")?;
    
    // Step 2: Show user the code
    println!();
    println!("{}", "=".repeat(60));
    println!("GitHub Copilot - Device Code Flow");
    println!("{}", "=".repeat(60));
    println!();
    println!("1. Open this URL in your browser:");
    println!("   {}", device_resp.verification_uri);
    println!();
    println!("2. Enter this code:");
    println!("   {}", device_resp.user_code);
    println!();
    println!("Waiting for authorization (expires in {} seconds)...", device_resp.expires_in);
    
    // Step 3: Poll for token
    let poll_interval = std::time::Duration::from_secs(device_resp.interval.max(5));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(device_resp.expires_in);
    
    loop {
        if std::time::Instant::now() > deadline {
            return Err(anyhow!("Authorization timed out"));
        }
        
        tokio::time::sleep(poll_interval).await;
        
        let token_resp: TokenResponse = client
            .post(TOKEN_URL)
            .header("Accept", "application/json")
            .form(&[
                ("client_id", CLIENT_ID),
                ("device_code", &device_resp.device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ])
            .send()
            .await
            .context("Failed to poll for token")?
            .json()
            .await
            .context("Failed to parse token response")?;
        
        if let Some(access_token) = token_resp.access_token {
            on_progress("Authorization successful!");
            return Ok(GithubCopilotTokens {
                access_token,
                token_type: token_resp.token_type.unwrap_or_else(|| "bearer".to_string()),
                scope: token_resp.scope.unwrap_or_default(),
            });
        }
        
        match token_resp.error.as_deref() {
            Some("authorization_pending") => {
                // Still waiting, continue polling
            }
            Some("slow_down") => {
                // Need to slow down
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
            Some("expired_token") => {
                return Err(anyhow!("Device code expired. Please try again."));
            }
            Some("access_denied") => {
                return Err(anyhow!("Authorization denied by user."));
            }
            Some(err) => {
                let desc = token_resp.error_description.unwrap_or_default();
                return Err(anyhow!("OAuth error: {} - {}", err, desc));
            }
            None => {
                // No error and no token - keep polling
            }
        }
    }
}
