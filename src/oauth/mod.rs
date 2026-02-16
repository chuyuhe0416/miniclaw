//! OAuth flows for various AI providers
//!
//! Supports:
//! - GitHub Copilot (Device Code Flow)
//! - OpenAI Codex (PKCE + Authorization Code)
//! - Google Gemini CLI (PKCE + Authorization Code)
//! - Google Antigravity (PKCE + Authorization Code)

mod pkce;
mod github_copilot;
mod openai_codex;
mod google_gemini;
mod google_antigravity;
mod refresh;

pub use github_copilot::{login_github_copilot, GithubCopilotTokens};
pub use openai_codex::{login_openai_codex, refresh_openai_codex_token, OpenAICodexTokens};
pub use google_gemini::{login_google_gemini, refresh_google_gemini_token, GoogleGeminiTokens};
pub use google_antigravity::{login_google_antigravity, refresh_google_antigravity_token, GoogleAntigravityTokens};
pub use refresh::refresh_oauth_tokens_if_needed;
