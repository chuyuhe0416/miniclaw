//! MiniClaw - Lightweight AI Gateway
//! A Rust rewrite of OpenClaw core functionality

mod config;
mod providers;
mod session;
mod tools;
mod memory_index;
mod cli;
mod commands;
mod oauth;

use anyhow::{anyhow, Result};
use config::Config;
use crate::providers::Message as AiMessage;
use crate::providers::ToolCall;
use providers::{
    anthropic::AnthropicProvider,
    copilot::CopilotProvider,
    deepseek::DeepSeekProvider,
    gemini::GeminiProvider,
    ollama::OllamaProvider,
    openai::OpenAIProvider,
    openai_codex::OpenAICodexProvider,
    CompletionRequest, Provider, ProviderRegistry, Role, StopReason,
};
use session::SessionStore;
use tools::{ToolRegistry, create_tools_with_cron, CronStore};
use teloxide::net::Download;
use std::sync::Arc;
use std::collections::HashMap;
use teloxide::{prelude::*, types::ParseMode};
use serde::Serialize;
use tokio::sync::RwLock;
use clap::Parser;

#[derive(Debug, Clone)]
struct UsageSnapshot {
    provider: String,
    windows: Vec<providers::UsageWindow>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Serialize)]
struct TaskRun {
    task_id: String,
    user_id: i64,
    input: String,
    status: String,
    steps: Vec<String>,
    started_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

/// Application state shared across handlers
struct AppState {
    config: Config,
    providers: ProviderRegistry,
    sessions: SessionStore,
    tools: ToolRegistry,
    usage_snapshots: Arc<RwLock<HashMap<i64, UsageSnapshot>>>,
    task_runs: Arc<RwLock<HashMap<i64, TaskRun>>>,
}

impl AppState {
    fn new(config: Config) -> Self {
        let mut providers = ProviderRegistry::new();
        
        // Register configured providers
        if let Some(ref anthropic) = config.providers.anthropic {
            if let Some(ref key) = anthropic.api_key {
                let mut provider = AnthropicProvider::new(key.clone());
                if let Some(ref url) = anthropic.base_url {
                    provider = provider.with_base_url(url.clone());
                }
                providers.register(Box::new(provider));
            }
        }
        
        if let Some(ref openai) = config.providers.openai {
            if let Some(ref key) = openai.api_key {
                let mut provider = OpenAIProvider::new(key.clone());
                if let Some(ref url) = openai.base_url {
                    provider = provider.with_base_url(url.clone());
                }
                providers.register(Box::new(provider));
            }
        }
        
        if let Some(ref deepseek) = config.providers.deepseek {
            if let Some(ref key) = deepseek.api_key {
                let mut provider = DeepSeekProvider::new(key.clone());
                if let Some(ref url) = deepseek.base_url {
                    provider = provider.with_base_url(url.clone());
                }
                providers.register(Box::new(provider));
            }
        }
        
        if let Some(ref gemini) = config.providers.gemini {
            if let Some(ref key) = gemini.api_key {
                let mut provider = GeminiProvider::new(key.clone());
                if let Some(ref url) = gemini.base_url {
                    provider = provider.with_base_url(url.clone());
                }
                providers.register(Box::new(provider));
            }
        } else if let Some(ref token) = config.oauth.google_gemini_access_token {
            let provider = GeminiProvider::from_oauth(token.clone());
            providers.register(Box::new(provider));
        }
        
        if let Some(ref ollama) = config.providers.ollama {
            let provider = OllamaProvider::new().with_base_url(ollama.base_url.clone());
            providers.register(Box::new(provider));
        }
        
        if let Some(ref copilot) = config.providers.copilot {
            // Allow OAuth token stored under [oauth].github_copilot_token
            let oauth_token = copilot
                .oauth_token
                .clone()
                .or_else(|| config.oauth.github_copilot_token.clone());

            let mut provider = if copilot.use_clawdbot_token {
                CopilotProvider::from_clawdbot()
            } else if let Some(token) = oauth_token {
                CopilotProvider::new(token)
            } else {
                // Fallback to clawdbot token
                CopilotProvider::from_clawdbot()
            };
            if let Some(ref url) = copilot.base_url {
                provider = provider.with_base_url(url.clone());
            }
            providers.register(Box::new(provider));
        }

        // OpenAI Codex (ChatGPT OAuth)
        if config.oauth.openai_codex_access_token.is_some() || config.oauth.openai_codex_refresh_token.is_some() {
            let provider = OpenAICodexProvider::new(
                config.oauth.openai_codex_access_token.clone(),
                config.oauth.openai_codex_refresh_token.clone(),
                config.oauth.openai_codex_expires_at,
            );
            providers.register(Box::new(provider));
        }
        
        let sessions = SessionStore::new(config.session.max_history);
        // Tools will be set separately with cron
        let tools = ToolRegistry::new();
        
        Self {
            config,
            providers,
            sessions,
            tools,
            usage_snapshots: Arc::new(RwLock::new(HashMap::new())),
            task_runs: Arc::new(RwLock::new(HashMap::new())),
        }
    }
    
    fn set_tools(&mut self, tools: ToolRegistry) {
        self.tools = tools;
    }
    
    fn get_provider(&self, model: &str) -> Option<&dyn Provider> {
        self.providers.find_provider(model)
    }
    
    fn get_model(&self, user_model: Option<&str>) -> String {
        user_model.map(String::from).unwrap_or_else(|| self.config.default_model.clone())
    }
}

type SharedState = Arc<RwLock<AppState>>;

#[tokio::main]
async fn main() -> Result<()> {
    // Initialize logging
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("miniclaw=info".parse().unwrap())
        )
        .init();

    dotenvy::dotenv().ok();

    let cli = crate::cli::Cli::parse();

    // Determine config path
    let config_path = cli
        .config
        .or_else(|| std::env::var("MINICLAW_CONFIG").ok().map(std::path::PathBuf::from))
        .unwrap_or_else(crate::cli::default_config_path);

    match cli.command {
        crate::cli::Commands::Daemon { workspace } => {
            run_daemon(config_path, workspace).await
        }
        crate::cli::Commands::Init { workspace, force } => {
            let ws = workspace.unwrap_or_else(crate::cli::default_workspace_dir);
            crate::commands::init::run(ws, force).await
        }
        crate::cli::Commands::Auth { command } => {
            crate::commands::auth::run(config_path, command).await
        }
        crate::cli::Commands::Doctor { workspace } => {
            crate::commands::doctor::run(config_path, workspace).await
        }
        crate::cli::Commands::InstallSystemd { user, enable_now } => {
            crate::commands::install_systemd::run(user, enable_now).await
        }
    }
}

async fn run_daemon(config_path: std::path::PathBuf, workspace_override: Option<std::path::PathBuf>) -> Result<()> {
    tracing::info!("🦞 MiniClaw starting...");

    let mut config = Config::load_with_env(&config_path)?;
    if let Some(ws) = workspace_override {
        config.workspace = ws.to_string_lossy().to_string();
    }

    // Ensure memory files exist
    {
        use std::path::Path;
        let workspace = Path::new(&config.workspace);
        let memory_dir = workspace.join("memory");
        let _ = tokio::fs::create_dir_all(&memory_dir).await;

        let memory_md = workspace.join("MEMORY.md");
        if !memory_md.exists() {
            let _ = tokio::fs::write(
                &memory_md,
                "# MEMORY.md\n\nLong-term memory for MiniClaw.\n\n- Add durable preferences, decisions, and ongoing projects here.\n"
            ).await;
        }
    }
    
    // Validate
    let bot_token = config.telegram.bot_token.clone()
        .ok_or_else(|| anyhow!("TELEGRAM_BOT_TOKEN not set"))?;
    
    let any_provider = config.providers.anthropic.as_ref().and_then(|p| p.api_key.as_ref()).is_some()
        || config.providers.openai.as_ref().and_then(|p| p.api_key.as_ref()).is_some()
        || config.providers.deepseek.as_ref().and_then(|p| p.api_key.as_ref()).is_some()
        || config.providers.gemini.as_ref().and_then(|p| p.api_key.as_ref()).is_some()
        || config.providers.ollama.is_some()
        || config.providers.copilot.as_ref().and_then(|p| p.oauth_token.as_ref()).is_some()
        || config.oauth.github_copilot_token.as_ref().is_some()
        || config.providers.copilot.as_ref().map(|p| p.use_clawdbot_token).unwrap_or(false)
        || config.oauth.openai_codex_refresh_token.as_ref().is_some()
        || config.oauth.google_gemini_refresh_token.as_ref().is_some()
        || config.oauth.google_antigravity_refresh_token.as_ref().is_some();

    if !any_provider {
        tracing::warn!("No AI providers configured! Set at least one API key.");
    }
    
    // Create tools with cron support
    let (tools, cron_store, cron_user_id) = create_tools_with_cron(&config.workspace);

    // Create state
    let state: SharedState = Arc::new(RwLock::new(AppState::new(config.clone())));

    // Spawn OAuth auto-refresh loop (best-effort)
    {
        let secrets_path = config_path
            .parent()
            .map(|p| p.join("secrets.toml"))
            .unwrap_or_else(|| std::path::PathBuf::from("secrets.toml"));
        let state2 = state.clone();
        tokio::spawn(async move {
            // Refresh every minute
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                if !secrets_path.exists() {
                    continue;
                }
                let mut guard = state2.write().await;
                if let Err(err) = crate::oauth::refresh_oauth_tokens_if_needed(&mut guard.config, &secrets_path).await {
                    tracing::debug!("oauth refresh skipped/failed: {}", err);
                }
            }
        });
    }

    // Set tools
    {
        let mut state_write = state.write().await;
        state_write.set_tools(tools);
    }
    
    // Load workspace persona files
    let system_prompt = build_system_prompt(&config).await;
    if !system_prompt.is_empty() {
        let mut state_write = state.write().await;
        state_write.config.system_prompt = Some(system_prompt);
        tracing::info!("📜 Loaded persona from workspace files");
    }
    
    // Create bot
    let bot = Bot::new(bot_token.clone());
    
    tracing::info!("🚀 Bot connected! Listening for messages...");
    
    // Start cron background task
    let cron_bot = Bot::new(bot_token);
    let cron_store_clone = cron_store.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(tokio::time::Duration::from_secs(30)).await;
            
            let due_jobs = cron_store_clone.get_due_jobs().await;
            for job in due_jobs {
                tracing::info!("Firing cron job: {}", job.id);
                let text = format!("⏰ Reminder: {}", job.text);
                if let Err(e) = cron_bot.send_message(ChatId(job.user_id), text).await {
                    tracing::error!("Failed to send reminder: {}", e);
                }
            }
        }
    });
    
    // Set up message handler - handle text, voice, and photos
    let handler = Update::filter_message()
        .branch(
            dptree::filter(|msg: Message| {
                msg.text().is_some() || msg.voice().is_some() || msg.photo().is_some()
            })
            .endpoint(handle_message)
        );
    
    Dispatcher::builder(bot, handler)
        .dependencies(dptree::deps![state, cron_user_id])
        .enable_ctrlc_handler()
        .build()
        .dispatch()
        .await;
    
    Ok(())
}

type CronUserId = Arc<tokio::sync::RwLock<i64>>;

async fn handle_message(
    bot: Bot,
    msg: teloxide::types::Message,
    state: SharedState,
    cron_user_id: CronUserId,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let user_id = msg.from.as_ref().map(|u| u.id.0 as i64).unwrap_or(0);
    let chat_id = msg.chat.id;
    
    // Set cron user_id for this request
    {
        let mut cron_uid = cron_user_id.write().await;
        *cron_uid = user_id;
    }
    
    // Check if user is allowed
    {
        let state = state.read().await;
        if !state.config.allowed_users.is_empty() 
            && !state.config.allowed_users.contains(&user_id) 
        {
            tracing::warn!("Unauthorized user: {}", user_id);
            bot.send_message(chat_id, "⛔ 你没有权限使用此机器人")
                .await?;
            return Ok(());
        }
    }
    
    // Extract text from message (including caption for photos)
    let mut text = msg.text().map(String::from);
    
    // Handle voice messages - transcribe to text
    if let Some(voice) = msg.voice() {
        let _ = bot.send_chat_action(chat_id, teloxide::types::ChatAction::Typing).await;
        
        // Download voice file
        let file = bot.get_file(&voice.file.id).await?;
        let voice_path = format!("/tmp/voice_{}.ogg", chrono::Utc::now().timestamp_millis());
        
        let mut file_data = Vec::new();
        bot.download_file(&file.path, &mut file_data).await?;
        tokio::fs::write(&voice_path, &file_data).await?;
        
        // Use whisper or similar for transcription (fallback to description)
        // For now, try using a simple command-line tool
        let transcription = transcribe_audio(&voice_path).await;
        let _ = tokio::fs::remove_file(&voice_path).await;
        
        match transcription {
            Ok(t) if !t.is_empty() => {
                text = Some(t);
            }
            _ => {
                bot.send_message(chat_id, "❌ 无法识别语音，请尝试发送文字").await?;
                return Ok(());
            }
        }
    }
    
    // Handle photos - convert to base64 for vision models
    let mut image_base64: Option<String> = None;
    if let Some(photos) = msg.photo() {
        let _ = bot.send_chat_action(chat_id, teloxide::types::ChatAction::Typing).await;
        
        // Get largest photo
        if let Some(photo) = photos.last() {
            let file = bot.get_file(&photo.file.id).await?;
            
            let mut file_data = Vec::new();
            bot.download_file(&file.path, &mut file_data).await?;
            
            // Convert to base64 for vision
            use base64::Engine;
            image_base64 = Some(base64::engine::general_purpose::STANDARD.encode(&file_data));
            
            // Use caption as text if present
            if text.is_none() {
                text = msg.caption().map(String::from);
            }
        }
    }
    
    // Build final text
    let final_text = match (&text, &image_base64) {
        (Some(t), _) => t.clone(),
        (None, Some(_)) => "请描述这张图片".to_string(),
        (None, None) => return Ok(()), // No content to process
    };
    
    // Handle commands
    if final_text.starts_with('/') {
        return handle_command(&bot, &msg, &final_text, &state).await;
    }
    
    // Send typing indicator
    let _ = bot.send_chat_action(chat_id, teloxide::types::ChatAction::Typing).await;
    
    // Regular message - send to AI
    let response = process_message(&state, user_id, &final_text, image_base64).await;
    
    match response {
        Ok((reply, attachments)) => {
            // Track if we sent audio (skip text reply in that case)
            let mut sent_audio = false;
            
            // Send any attachments first (audio, images, etc.)
            for attachment in attachments {
                let path = std::path::Path::new(&attachment.path);
                if path.exists() {
                    if attachment.mime_type.starts_with("audio/") {
                        // Send as voice message
                        let file = teloxide::types::InputFile::file(path);
                        if let Err(e) = bot.send_voice(chat_id, file).await {
                            tracing::error!("Failed to send voice: {}", e);
                        } else {
                            sent_audio = true;
                        }
                    } else if attachment.mime_type.starts_with("image/") {
                        // Send as photo
                        let file = teloxide::types::InputFile::file(path);
                        if let Err(e) = bot.send_photo(chat_id, file).await {
                            tracing::error!("Failed to send photo: {}", e);
                        } else {
                            tracing::info!("📸 Sent photo: {}", attachment.path);
                        }
                    }
                }
            }
            
            // Skip text reply if we sent audio (to avoid redundant description)
            if sent_audio {
                return Ok(());
            }
            
            // Split long messages (Telegram limit: 4096)
            for chunk in split_message(&reply, 4000) {
                // Try with markdown first, fallback to plain text
                let result = bot.send_message(chat_id, chunk)
                    .parse_mode(ParseMode::Html)
                    .await;
                
                if result.is_err() {
                    // Fallback without markdown
                    bot.send_message(chat_id, chunk).await?;
                }
            }
        }
        Err(e) => {
            tracing::error!("Error processing message: {}", e);
            bot.send_message(chat_id, format!("❌ 错误: {}", e)).await?;
        }
    }
    
    Ok(())
}

async fn handle_command(
    bot: &Bot,
    msg: &teloxide::types::Message,
    text: &str,
    state: &SharedState,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let chat_id = msg.chat.id;
    let user_id = msg.from.as_ref().map(|u| u.id.0 as i64).unwrap_or(0);
    
    let parts: Vec<&str> = text.split_whitespace().collect();
    let command = parts.first().map(|s| *s).unwrap_or("");
    
    match command {
        "/start" | "/help" => {
            let help = r#"🦞 *MiniClaw* - 轻量级 AI 助手

*命令:*
/help - 显示帮助
/model - 查看/切换模型
/models - 列出可用模型
/clear - 清除对话历史
/status - 查看状态
/capabilities - 查看助手能力

我不仅能回答问题，也能执行任务：读写文件、跑命令、网页检索、浏览器操作、记忆检索、定时提醒。"#;
            bot.send_message(chat_id, help)
                .parse_mode(ParseMode::Html)
                .await?;
        }
        
        "/model" => {
            let state_read = state.read().await;
            let current = state_read.sessions.get_model(user_id).await
                .unwrap_or_else(|| state_read.config.default_model.clone());
            
            if parts.len() > 1 {
                // Set model
                let new_model = parts[1..].join(" ");
                drop(state_read);
                
                let state_write = state.read().await;
                state_write.sessions.set_model(user_id, new_model.clone()).await;
                
                bot.send_message(chat_id, format!("✅ 模型已切换为: `{}`", new_model))
                    .parse_mode(ParseMode::Html)
                    .await?;
            } else {
                bot.send_message(chat_id, format!("当前模型: `{}`\n\n使用 `/model <名称>` 切换", current))
                    .parse_mode(ParseMode::Html)
                    .await?;
            }
        }
        
        "/models" => {
            let state_read = state.read().await;
            let providers = state_read.providers.list();
            let mut msg_text = String::from("*可用的 AI 提供商:*\n\n");
            
            for p in providers {
                msg_text.push_str(&format!("• {}\n", p));
            }
            
            msg_text.push_str("\n*示例模型名:*\n");
            msg_text.push_str("• `anthropic/claude-sonnet-4-20250514`\n");
            msg_text.push_str("• `openai/gpt-4o`\n");
            msg_text.push_str("• `deepseek/deepseek-chat`\n");
            msg_text.push_str("• `gemini/gemini-2.0-flash`\n");
            msg_text.push_str("• `ollama/llama3`\n");
            
            bot.send_message(chat_id, msg_text)
                .parse_mode(ParseMode::Html)
                .await?;
        }
        
        "/capabilities" => {
            let state_read = state.read().await;
            let providers = state_read.providers.list();
            let text = format!(
                "🧠 我是任务型助手（Agent）\n\n可用能力：\n• 多轮工具调用（自动规划-执行-回填）\n• 文件读写/编辑、命令执行\n• Web 搜索/抓取、浏览器自动化\n• 记忆检索（MEMORY.md + daily memory）\n• 定时提醒（cron）\n\n当前已连接模型提供商：{}",
                if providers.is_empty() { "无".to_string() } else { providers.join(", ") }
            );
            bot.send_message(chat_id, text).await?;
        }

        "/clear" => {
            let state_read = state.read().await;
            state_read.sessions.clear(user_id).await;
            bot.send_message(chat_id, "🗑️ 对话历史已清除").await?;
        }
        
        "/status" => {
            let state_read = state.read().await;
            let session_count = state_read.sessions.count().await;
            let providers = state_read.providers.list();
            let current_model = state_read.sessions.get_model(user_id).await
                .unwrap_or_else(|| state_read.config.default_model.clone());

            let usage_line = {
                let usage_guard = state_read.usage_snapshots.read().await;
                if let Some(snap) = usage_guard.get(&user_id) {
                    let mut parts = Vec::new();
                    for w in &snap.windows {
                        let pct = match (w.remaining, w.limit) {
                            (Some(r), Some(l)) if l > 0.0 => Some((r / l * 100.0).clamp(0.0, 100.0)),
                            _ => None,
                        };
                        let left = pct.map(|p| format!("{:.0}% left", p)).unwrap_or_else(|| "unknown left".to_string());
                        let reset = w.reset_seconds
                            .map(format_remaining)
                            .unwrap_or_else(|| "unknown reset".to_string());
                        parts.push(format!("{} {} ⏱{}", w.name, left, reset));
                    }
                    if parts.is_empty() {
                        "📊 Usage: unavailable".to_string()
                    } else {
                        let age_sec = (chrono::Utc::now() - snap.updated_at).num_seconds().max(0);
                        format!("📊 Usage: {} · src {} · {}s ago", parts.join(" · "), snap.provider, age_sec)
                    }
                } else {
                    "📊 Usage: unavailable (no provider headers yet)".to_string()
                }
            };
            
            let task_line = {
                let tasks = state_read.task_runs.read().await;
                if let Some(t) = tasks.get(&user_id) {
                    format!("🛠️ Task: {} · steps {}", t.status, t.steps.len())
                } else {
                    "🛠️ Task: idle".to_string()
                }
            };

            let status = format!(
                "🦞 MiniClaw\n\n\
                🧠 Model: {}\n\
                📚 Context: session messages + memory context\n\
                {}\n\
                {}\n\
                🧵 Sessions: {}\n\
                🔌 Providers: {}",
                current_model,
                usage_line,
                task_line,
                session_count,
                providers.join(", ")
            );
            
            bot.send_message(chat_id, status)
                .parse_mode(ParseMode::Html)
                .await?;
        }
        
        _ => {
            bot.send_message(chat_id, "未知命令，使用 /help 查看帮助").await?;
        }
    }
    
    Ok(())
}

async fn process_message(
    state: &SharedState,
    user_id: i64,
    text: &str,
    image_base64: Option<String>,
) -> Result<(String, Vec<tools::ToolAttachment>)> {
    let task_id = uuid::Uuid::new_v4().to_string();
    {
        let state_read = state.read().await;
        state_read.sessions.add_message(user_id, Role::User, text.to_string(), image_base64).await;
        let mut tasks = state_read.task_runs.write().await;
        tasks.insert(user_id, TaskRun {
            task_id: task_id.clone(),
            user_id,
            input: text.to_string(),
            status: "running".to_string(),
            steps: vec!["received".to_string()],
            started_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        });
    }

    const MAX_ITERATIONS: usize = 20;
    let mut final_response = String::new();
    let mut pending_attachments: Vec<tools::ToolAttachment> = Vec::new();

    for iteration in 0..MAX_ITERATIONS {
        let state_read = state.read().await;

        let model = state_read.sessions.get_model(user_id).await
            .unwrap_or_else(|| state_read.config.default_model.clone());

        let provider = state_read.get_provider(&model)
            .ok_or_else(|| anyhow!("没有找到支持模型 '{}' 的提供商", model))?;

        let mut messages: Vec<AiMessage> = Vec::new();

        if let Some(ref system) = state_read.config.system_prompt {
            messages.push(AiMessage {
                role: Role::System,
                content: system.clone(),
                tool_calls: None,
                tool_call_id: None,
                image_base64: None,
            });
        }

        let routing_hint = build_tool_routing_hint(text);
        messages.push(AiMessage {
            role: Role::System,
            content: routing_hint,
            tool_calls: None,
            tool_call_id: None,
            image_base64: None,
        });

        if let Ok(mem_ctx) = build_memory_context(&state_read.config.workspace, text).await {
            if !mem_ctx.is_empty() {
                messages.push(AiMessage {
                    role: Role::System,
                    content: mem_ctx,
                    tool_calls: None,
                    tool_call_id: None,
                    image_base64: None,
                });
            }
        }

        messages.extend(state_read.sessions.get_messages(user_id).await);

        let tools = Some(state_read.tools.to_openai_functions());

        let request = CompletionRequest {
            model: model.clone(),
            messages,
            max_tokens: Some(4096),
            temperature: Some(0.6),
            stream: false,
            tools,
        };

        tracing::info!("Agent loop iteration {} - calling {} with model {}", iteration, provider.name(), model);
        let provider_name = provider.name().to_string();
        let response = provider.complete(request).await?;

        {
            let mut tasks = state_read.task_runs.write().await;
            if let Some(t) = tasks.get_mut(&user_id) {
                t.steps.push(format!("iteration:{} provider:{}", iteration, provider_name));
                t.updated_at = chrono::Utc::now();
            }
        }

        if let Some(usage) = response.usage.clone() {
            let usage_store = state_read.usage_snapshots.clone();
            let mut guard = usage_store.write().await;
            guard.insert(user_id, UsageSnapshot {
                provider: provider_name,
                windows: usage.windows,
                updated_at: chrono::Utc::now(),
            });
        }

        if let Some(ref tool_calls) = response.tool_calls {
            if !tool_calls.is_empty() {
                state_read.sessions.add_message_with_tools(
                    user_id,
                    Role::Assistant,
                    response.content.clone(),
                    Some(tool_calls.clone()),
                ).await;

                for tool_call in tool_calls {
                    tracing::info!("Executing tool: {}", tool_call.name);
                    let result = if let Some(tool) = state_read.tools.get(&tool_call.name) {
                        let mut last = tools::ToolResult::error("tool not executed");
                        for attempt in 0..2 {
                            match tool.execute(tool_call.arguments.clone()).await {
                                Ok(r) => {
                                    if r.success || attempt == 1 {
                                        last = r;
                                        break;
                                    }
                                    last = r;
                                }
                                Err(e) => {
                                    last = tools::ToolResult::error(format!("Tool execution error: {}", e));
                                }
                            }
                        }
                        last
                    } else {
                        tools::ToolResult::error(format!("Unknown tool: {}", tool_call.name))
                    };

                    if let Some(ref attachment) = result.attachment {
                        pending_attachments.push(attachment.clone());
                    }

                    {
                        let mut tasks = state_read.task_runs.write().await;
                        if let Some(t) = tasks.get_mut(&user_id) {
                            t.steps.push(format!("tool:{} success:{}", tool_call.name, result.success));
                            t.updated_at = chrono::Utc::now();
                        }
                    }

                    let result_content = if result.success {
                        result.output
                    } else {
                        format!("Error: {}", result.error.unwrap_or_default())
                    };

                    state_read.sessions.add_tool_result(user_id, tool_call.id.clone(), result_content).await;
                }

                drop(state_read);
                continue;
            }
        }

        final_response = response.content.clone();
        state_read.sessions.add_message(user_id, Role::Assistant, response.content, None).await;

        {
            let mut tasks = state_read.task_runs.write().await;
            if let Some(t) = tasks.get_mut(&user_id) {
                t.status = "done".to_string();
                t.steps.push("completed".to_string());
                t.updated_at = chrono::Utc::now();
                let _ = append_task_log(&state_read.config.workspace, t).await;
            }
        }

        break;
    }

    if final_response.is_empty() {
        let state_read = state.read().await;
        let mut tasks = state_read.task_runs.write().await;
        if let Some(t) = tasks.get_mut(&user_id) {
            t.status = "failed".to_string();
            t.steps.push("failed:max-iterations".to_string());
            t.updated_at = chrono::Utc::now();
            let _ = append_task_log(&state_read.config.workspace, t).await;
        }
        return Err(anyhow!("Agent loop exceeded maximum iterations"));
    }

    Ok((final_response, pending_attachments))
}

fn format_remaining(sec: i64) -> String {
    let mut s = sec.max(0);
    let d = s / 86400;
    s %= 86400;
    let h = s / 3600;
    s %= 3600;
    let m = s / 60;
    if d > 0 {
        format!("{}d {}h", d, h)
    } else if h > 0 {
        format!("{}h {}m", h, m)
    } else {
        format!("{}m", m)
    }
}

fn build_tool_routing_hint(user_text: &str) -> String {
    let t = user_text.to_lowercase();
    let route = if t.contains("查") || t.contains("搜索") || t.contains("新闻") || t.contains("search") {
        "优先使用 web_search/web_fetch，给出来源。"
    } else if t.contains("文件") || t.contains("代码") || t.contains("修改") || t.contains("read") || t.contains("write") {
        "优先使用 read/write/edit/exec 实际操作，不要只讲思路。"
    } else if t.contains("截图") || t.contains("网页") || t.contains("浏览器") {
        "优先使用 browser_* 工具执行并返回结果。"
    } else if t.contains("提醒") || t.contains("定时") {
        "优先使用 cron 工具创建提醒。"
    } else {
        "如任务可通过工具完成，优先执行而非纯回答。"
    };

    format!(
        "你是全能任务助手，不是纯问答机器人。执行策略：先理解目标，再调用工具完成，再用简洁中文汇报结果。{}"
    , route)
}

async fn build_memory_context(workspace: &str, user_text: &str) -> Result<String> {
    let lower = user_text.to_lowercase();
    let memory_sensitive = ["之前", "上次", "记得", "偏好", "todo", "待办", "日期", "时间", "谁", "计划"]
        .iter()
        .any(|k| lower.contains(k));

    if !memory_sensitive {
        return Ok(String::new());
    }

    let ws = std::path::Path::new(workspace);
    let mut snippets = Vec::new();

    let memory_md = ws.join("MEMORY.md");
    if memory_md.exists() {
        if let Ok(c) = tokio::fs::read_to_string(&memory_md).await {
            snippets.push(format!("[MEMORY.md]\n{}", c.lines().take(40).collect::<Vec<_>>().join("\n")));
        }
    }

    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let yesterday = (chrono::Local::now() - chrono::Duration::days(1)).format("%Y-%m-%d").to_string();
    for d in [today, yesterday] {
        let p = ws.join("memory").join(format!("{}.md", d));
        if p.exists() {
            if let Ok(c) = tokio::fs::read_to_string(&p).await {
                snippets.push(format!("[memory/{}.md]\n{}", d, c.lines().take(40).collect::<Vec<_>>().join("\n")));
            }
        }
    }

    if snippets.is_empty() {
        Ok("用户在问历史/偏好相关内容，但未检索到本地记忆文件。请在回答中说明记忆不足。".to_string())
    } else {
        Ok(format!("以下是可用记忆上下文（回答历史/偏好问题时优先参考）：\n\n{}", snippets.join("\n\n---\n\n")))
    }
}

async fn append_task_log(workspace: &str, task: &TaskRun) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let log_dir = std::path::Path::new(workspace).join("logs");
    let _ = tokio::fs::create_dir_all(&log_dir).await;
    let path = log_dir.join("agent-runs.jsonl");
    let mut f = tokio::fs::OpenOptions::new().create(true).append(true).open(path).await?;
    let line = serde_json::to_string(task)?;
    f.write_all(format!("{}\n", line).as_bytes()).await?;
    Ok(())
}

fn split_message(text: &str, max_len: usize) -> Vec<&str> {
    if text.len() <= max_len {
        return vec![text];
    }
    
    let mut chunks = Vec::new();
    let mut start = 0;
    
    while start < text.len() {
        let end = (start + max_len).min(text.len());
        
        // Try to split at newline or space
        let actual_end = if end < text.len() {
            text[start..end]
                .rfind('\n')
                .or_else(|| text[start..end].rfind(' '))
                .map(|i| start + i + 1)
                .unwrap_or(end)
        } else {
            end
        };
        
        chunks.push(&text[start..actual_end]);
        start = actual_end;
    }
    
    chunks
}

/// Transcribe audio file to text using whisper.cpp or similar
async fn transcribe_audio(path: &str) -> Result<String> {
    use tokio::process::Command;
    
    // Try whisper.cpp first (if installed)
    let whisper_result = Command::new("whisper-cpp")
        .arg("-m")
        .arg("/root/models/ggml-base.bin")
        .arg("-f")
        .arg(path)
        .arg("-otxt")
        .output()
        .await;
    
    if let Ok(output) = whisper_result {
        if output.status.success() {
            let txt_path = format!("{}.txt", path);
            if let Ok(text) = tokio::fs::read_to_string(&txt_path).await {
                let _ = tokio::fs::remove_file(&txt_path).await;
                return Ok(text.trim().to_string());
            }
        }
    }
    
    // Fallback: try openai-whisper CLI
    let whisper_result = Command::new("whisper")
        .arg(path)
        .arg("--model")
        .arg("base")
        .arg("--language")
        .arg("Chinese")
        .arg("--output_format")
        .arg("txt")
        .output()
        .await;
    
    if let Ok(output) = whisper_result {
        if output.status.success() {
            let txt_path = path.replace(".ogg", ".txt");
            if let Ok(text) = tokio::fs::read_to_string(&txt_path).await {
                let _ = tokio::fs::remove_file(&txt_path).await;
                return Ok(text.trim().to_string());
            }
        }
    }
    
    // Try Deepgram API (available via DEEPGRAM_API_KEY)
    // Try Chinese first, then English if Chinese returns empty
    if let Ok(deepgram_key) = std::env::var("DEEPGRAM_API_KEY") {
        let client = reqwest::Client::new();
        let audio_data = tokio::fs::read(path).await?;
        
        // Try languages in order: Chinese, then English
        for lang in ["zh", "en"] {
            let url = format!(
                "https://api.deepgram.com/v1/listen?model=nova-2&language={}&punctuate=true&smart_format=true",
                lang
            );
            
            let response = client
                .post(&url)
                .header("Authorization", format!("Token {}", deepgram_key))
                .header("Content-Type", "audio/ogg")
                .body(audio_data.clone())
                .send()
                .await?;
            
            if response.status().is_success() {
                let json: serde_json::Value = response.json().await?;
                if let Some(transcript) = json["results"]["channels"][0]["alternatives"][0]["transcript"].as_str() {
                    let trimmed = transcript.trim();
                    // If we got valid text (not empty and not just punctuation), use it
                    if !trimmed.is_empty() && trimmed.chars().any(|c| c.is_alphanumeric()) {
                        tracing::info!("Deepgram transcription (lang={}): {}", lang, trimmed);
                        return Ok(trimmed.to_string());
                    }
                }
            }
        }
    }
    
    // Fallback: Use Groq Whisper API (free, excellent multilingual support)
    if let Ok(groq_key) = std::env::var("GROQ_API_KEY") {
        let client = reqwest::Client::new();
        let audio_data = tokio::fs::read(path).await?;
        
        // Whisper auto-detects language, no need to specify
        let form = reqwest::multipart::Form::new()
            .text("model", "whisper-large-v3")
            .part("file", reqwest::multipart::Part::bytes(audio_data)
                .file_name("audio.ogg")
                .mime_str("audio/ogg")?);
        
        let response = client
            .post("https://api.groq.com/openai/v1/audio/transcriptions")
            .header("Authorization", format!("Bearer {}", groq_key))
            .multipart(form)
            .send()
            .await?;
        
        if response.status().is_success() {
            let json: serde_json::Value = response.json().await?;
            if let Some(text) = json["text"].as_str() {
                return Ok(text.trim().to_string());
            }
        }
    }
    
    Err(anyhow!("No speech recognition available. Set GROQ_API_KEY for free Whisper API"))
}

/// Build system prompt from workspace files (SOUL.md, AGENTS.md, etc.)
async fn build_system_prompt(config: &Config) -> String {
    use tokio::fs;
    use std::path::Path;
    
    let workspace = Path::new(&config.workspace);
    let mut parts = Vec::new();
    
    // Priority order: SOUL.md > AGENTS.md > config system_prompt
    // Read SOUL.md
    let soul_path = workspace.join("SOUL.md");
    if let Ok(content) = fs::read_to_string(&soul_path).await {
        parts.push(format!("## SOUL.md\n{}", content.trim()));
    }
    
    // Read AGENTS.md
    let agents_path = workspace.join("AGENTS.md");
    if let Ok(content) = fs::read_to_string(&agents_path).await {
        parts.push(format!("## AGENTS.md\n{}", content.trim()));
    }
    
    // Read USER.md
    let user_path = workspace.join("USER.md");
    if let Ok(content) = fs::read_to_string(&user_path).await {
        parts.push(format!("## USER.md\n{}", content.trim()));
    }
    
    // Read IDENTITY.md
    let identity_path = workspace.join("IDENTITY.md");
    if let Ok(content) = fs::read_to_string(&identity_path).await {
        parts.push(format!("## IDENTITY.md\n{}", content.trim()));
    }
    
    // Read TOOLS.md
    let tools_path = workspace.join("TOOLS.md");
    if let Ok(content) = fs::read_to_string(&tools_path).await {
        parts.push(format!("## TOOLS.md\n{}", content.trim()));
    }
    
    // Add current date/time
    let now = chrono::Local::now();
    parts.push(format!(
        "## Current Date & Time\n\nToday is: {} ({})\nTimezone: {}",
        now.format("%Y-%m-%d %H:%M:%S"),
        now.format("%A"),  // Day of week
        now.format("%Z")
    ));
    
    // Add tool descriptions
    parts.push(format!(r#"## Capabilities & Tools

You have MULTIMODAL CAPABILITIES:
- **Vision**: You can SEE images sent by the user directly. When a user sends an image, it is included in your context. You can describe it, analyze it, or answer questions about it.
- **Tools**: You have the following tools for file/system operations:
  - **exec**: Execute shell commands. Parameters: command (required), workdir, timeout
  - **read**: Read file contents. Parameters: path (required), offset, limit  
  - **write**: Write content to a file. Parameters: path (required), content (required)
  - **edit**: Edit file by replacing text. Parameters: path (required), old_string (required), new_string (required)
  - **browser_open**: Open a URL in headless browser
  - **browser_screenshot**: Take a screenshot (image sent automatically)
  - **browser_get_text**: Get page text content
  - **browser_click**: Click element by CSS selector
  - **browser_type**: Type into input field
  - **browser_eval**: Execute JavaScript
  - **browser_close**: Close browser
  - **memory_search**: Search MEMORY.md and memory/*.md for relevant context
  - **memory_get**: Read a snippet from MEMORY.md or memory/*.md (use after memory_search)
  - **memory_append**: Append a note to MEMORY.md or today's daily memory file

Your working directory is: {}

## IMPORTANT RULES:
1. You are an action-oriented assistant. For executable requests, do the work with tools first, then report concise results.
2. Use a multi-step loop: understand goal -> choose tools -> execute -> verify -> summarize. Do not stop at generic advice.
3. If a tool step fails, retry once with adjusted parameters, then report failure clearly.
4. When tools produce files/attachments (screenshots, audio, etc.), they are sent AUTOMATICALLY to the user. Do NOT include file paths or markdown image links in your response.
5. After taking a screenshot, just say something like "这是百度首页的截图" - the image is already being sent.
6. Never include `sandbox:`, `file://`, or raw file paths in your responses.
7. Memory policy: before answering questions about prior preferences, past decisions, dates, people, or todos, you MUST call memory_search first. If you use a result, call memory_get to pull the exact lines.
8. Use memory_append when the user says “记住这个 / remember this / 保存一下”.
9. Respond naturally as a helpful assistant, not as a technical system."#, config.workspace));
    
    // If we have workspace files, combine them; otherwise use config
    if !parts.is_empty() {
        parts.join("\n\n---\n\n")
    } else if let Some(ref prompt) = config.system_prompt {
        prompt.clone()
    } else {
        String::new()
    }
}
