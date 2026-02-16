//! Browser automation tools using Chrome DevTools Protocol

use super::{Tool, ToolDefinition, ToolParameter, ToolResult};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use chromiumoxide::{Browser, BrowserConfig};
use chromiumoxide::cdp::browser_protocol::page::CaptureScreenshotFormat;
use futures::StreamExt;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::RwLock;
use once_cell::sync::Lazy;

/// Global browser instance (shared across all tools)
static BROWSER: Lazy<Arc<RwLock<Option<BrowserInstance>>>> = Lazy::new(|| {
    Arc::new(RwLock::new(None))
});

struct BrowserInstance {
    browser: Browser,
    #[allow(dead_code)]
    handle: tokio::task::JoinHandle<()>,
}

/// Launch browser if not already running
async fn ensure_browser() -> Result<()> {
    let mut guard = BROWSER.write().await;
    if guard.is_some() {
        return Ok(());
    }
    
    tracing::info!("🌐 Launching headless Chrome...");
    
    let (browser, mut handler) = Browser::launch(
        BrowserConfig::builder()
            .chrome_executable("/usr/bin/google-chrome")
            .arg("--headless=new")
            .arg("--disable-gpu")
            .arg("--no-sandbox")
            .arg("--disable-dev-shm-usage")
            .arg("--disable-setuid-sandbox")
            .window_size(1920, 1080)
            .build()
            .map_err(|e| anyhow!("Failed to build browser config: {}", e))?
    ).await.map_err(|e| anyhow!("Failed to launch browser: {}", e))?;
    
    let handle = tokio::spawn(async move {
        while let Some(_) = handler.next().await {}
    });
    
    *guard = Some(BrowserInstance { browser, handle });
    tracing::info!("🌐 Chrome launched successfully");
    Ok(())
}

// ============ Browser Open Tool ============

pub struct BrowserOpenTool;

impl BrowserOpenTool {
    pub fn new() -> Self { Self }
}

#[async_trait]
impl Tool for BrowserOpenTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "browser_open".to_string(),
            description: "Open a URL in the headless browser. Returns page title.".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "url".to_string(),
                    description: "The URL to navigate to".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
            ],
        }
    }
    
    async fn execute(&self, params: HashMap<String, Value>) -> Result<ToolResult> {
        let mut url = params.get("url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("Missing required parameter: url"))?
            .to_string();
        
        // Ensure URL has protocol
        if !url.starts_with("http://") && !url.starts_with("https://") {
            url = format!("https://{}", url);
        }
        
        tracing::info!("🌐 Opening URL: {}", url);
        
        ensure_browser().await?;
        
        let guard = BROWSER.read().await;
        let instance = guard.as_ref().ok_or_else(|| anyhow!("Browser not initialized"))?;
        
        // Close all existing pages first to avoid confusion
        let existing_pages = instance.browser.pages().await
            .map_err(|e| anyhow!("Failed to get pages: {}", e))?;
        for page in existing_pages {
            let _ = page.close().await;
        }
        
        let page = instance.browser.new_page(&url).await
            .map_err(|e| anyhow!("Failed to open page: {}", e))?;
        
        // Wait for page to load
        tokio::time::sleep(tokio::time::Duration::from_secs(3)).await;
        
        let title = page.get_title().await
            .map_err(|e| anyhow!("Failed to get title: {}", e))?
            .unwrap_or_else(|| "Untitled".to_string());
        
        tracing::info!("🌐 Page loaded: {} ({})", title, url);
        
        Ok(ToolResult::success(format!("✅ Opened: {} ({})", title, url)))
    }
}

// ============ Browser Screenshot Tool ============

pub struct BrowserScreenshotTool {
    output_dir: PathBuf,
}

impl BrowserScreenshotTool {
    pub fn new(output_dir: impl Into<PathBuf>) -> Self {
        Self { output_dir: output_dir.into() }
    }
}

#[async_trait]
impl Tool for BrowserScreenshotTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "browser_screenshot".to_string(),
            description: "Take a screenshot of the current browser page. Use browser_open first.".to_string(),
            parameters: vec![],
        }
    }
    
    async fn execute(&self, _params: HashMap<String, Value>) -> Result<ToolResult> {
        ensure_browser().await?;
        
        let guard = BROWSER.read().await;
        let instance = guard.as_ref().ok_or_else(|| anyhow!("Browser not initialized"))?;
        
        let pages = instance.browser.pages().await
            .map_err(|e| anyhow!("Failed to get pages: {}", e))?;
        
        let page = pages.last()
            .ok_or_else(|| anyhow!("No pages open. Use browser_open first."))?;
        
        let screenshot = page.screenshot(
            chromiumoxide::page::ScreenshotParams::builder()
                .format(CaptureScreenshotFormat::Png)
                .full_page(false)
                .build()
        ).await.map_err(|e| anyhow!("Screenshot failed: {}", e))?;
        
        // Ensure output directory exists
        tokio::fs::create_dir_all(&self.output_dir).await?;
        
        let filename = format!("screenshot_{}.png", chrono::Utc::now().timestamp_millis());
        let path = self.output_dir.join(&filename);
        tokio::fs::write(&path, &screenshot).await?;
        
        Ok(ToolResult::success_with_attachment(
            "📸 Screenshot taken successfully. The image will be sent automatically.",
            path.to_string_lossy().to_string(),
            "image/png".to_string(),
        ))
    }
}

// ============ Browser Get Text Tool ============

pub struct BrowserGetTextTool;

impl BrowserGetTextTool {
    pub fn new() -> Self { Self }
}

#[async_trait]
impl Tool for BrowserGetTextTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "browser_get_text".to_string(),
            description: "Get the text content of the current browser page.".to_string(),
            parameters: vec![],
        }
    }
    
    async fn execute(&self, _params: HashMap<String, Value>) -> Result<ToolResult> {
        ensure_browser().await?;
        
        let guard = BROWSER.read().await;
        let instance = guard.as_ref().ok_or_else(|| anyhow!("Browser not initialized"))?;
        
        let pages = instance.browser.pages().await
            .map_err(|e| anyhow!("Failed to get pages: {}", e))?;
        
        let page = pages.last()
            .ok_or_else(|| anyhow!("No pages open. Use browser_open first."))?;
        
        let content = page.evaluate("document.body.innerText")
            .await
            .map_err(|e| anyhow!("Failed to get text: {}", e))?;
        
        let text = content.into_value::<String>()
            .unwrap_or_else(|_| "Unable to extract text".to_string());
        
        // Truncate if too long
        let output = if text.len() > 8000 {
            format!("{}...\n[Truncated, {} chars total]", &text[..8000], text.len())
        } else {
            text
        };
        
        Ok(ToolResult::success(output))
    }
}

// ============ Browser Click Tool ============

pub struct BrowserClickTool;

impl BrowserClickTool {
    pub fn new() -> Self { Self }
}

#[async_trait]
impl Tool for BrowserClickTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "browser_click".to_string(),
            description: "Click on an element by CSS selector.".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "selector".to_string(),
                    description: "CSS selector of the element to click".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
            ],
        }
    }
    
    async fn execute(&self, params: HashMap<String, Value>) -> Result<ToolResult> {
        let selector = params.get("selector")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("Missing required parameter: selector"))?;
        
        ensure_browser().await?;
        
        let guard = BROWSER.read().await;
        let instance = guard.as_ref().ok_or_else(|| anyhow!("Browser not initialized"))?;
        
        let pages = instance.browser.pages().await
            .map_err(|e| anyhow!("Failed to get pages: {}", e))?;
        
        let page = pages.last()
            .ok_or_else(|| anyhow!("No pages open. Use browser_open first."))?;
        
        let element = page.find_element(selector).await
            .map_err(|e| anyhow!("Element not found '{}': {}", selector, e))?;
        
        element.click().await
            .map_err(|e| anyhow!("Click failed: {}", e))?;
        
        tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
        
        Ok(ToolResult::success(format!("✅ Clicked: {}", selector)))
    }
}

// ============ Browser Type Tool ============

pub struct BrowserTypeTool;

impl BrowserTypeTool {
    pub fn new() -> Self { Self }
}

#[async_trait]
impl Tool for BrowserTypeTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "browser_type".to_string(),
            description: "Type text into an input element.".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "selector".to_string(),
                    description: "CSS selector of the input element".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
                ToolParameter {
                    name: "text".to_string(),
                    description: "Text to type".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
            ],
        }
    }
    
    async fn execute(&self, params: HashMap<String, Value>) -> Result<ToolResult> {
        let selector = params.get("selector")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("Missing required parameter: selector"))?;
        let text = params.get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("Missing required parameter: text"))?;
        
        ensure_browser().await?;
        
        let guard = BROWSER.read().await;
        let instance = guard.as_ref().ok_or_else(|| anyhow!("Browser not initialized"))?;
        
        let pages = instance.browser.pages().await
            .map_err(|e| anyhow!("Failed to get pages: {}", e))?;
        
        let page = pages.last()
            .ok_or_else(|| anyhow!("No pages open. Use browser_open first."))?;
        
        let element = page.find_element(selector).await
            .map_err(|e| anyhow!("Element not found '{}': {}", selector, e))?;
        
        element.click().await
            .map_err(|e| anyhow!("Focus failed: {}", e))?;
        
        element.type_str(text).await
            .map_err(|e| anyhow!("Type failed: {}", e))?;
        
        Ok(ToolResult::success(format!("✅ Typed '{}' into {}", text, selector)))
    }
}

// ============ Browser Eval Tool ============

pub struct BrowserEvalTool;

impl BrowserEvalTool {
    pub fn new() -> Self { Self }
}

#[async_trait]
impl Tool for BrowserEvalTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "browser_eval".to_string(),
            description: "Execute JavaScript in the browser and return the result.".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "script".to_string(),
                    description: "JavaScript code to execute".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
            ],
        }
    }
    
    async fn execute(&self, params: HashMap<String, Value>) -> Result<ToolResult> {
        let script = params.get("script")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("Missing required parameter: script"))?;
        
        ensure_browser().await?;
        
        let guard = BROWSER.read().await;
        let instance = guard.as_ref().ok_or_else(|| anyhow!("Browser not initialized"))?;
        
        let pages = instance.browser.pages().await
            .map_err(|e| anyhow!("Failed to get pages: {}", e))?;
        
        let page = pages.last()
            .ok_or_else(|| anyhow!("No pages open. Use browser_open first."))?;
        
        let result = page.evaluate(script).await
            .map_err(|e| anyhow!("Script execution failed: {}", e))?;
        
        let value = result.into_value::<Value>()
            .unwrap_or(Value::Null);
        
        Ok(ToolResult::success(serde_json::to_string_pretty(&value)?))
    }
}

// ============ Browser Close Tool ============

pub struct BrowserCloseTool;

impl BrowserCloseTool {
    pub fn new() -> Self { Self }
}

#[async_trait]
impl Tool for BrowserCloseTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "browser_close".to_string(),
            description: "Close the headless browser.".to_string(),
            parameters: vec![],
        }
    }
    
    async fn execute(&self, _params: HashMap<String, Value>) -> Result<ToolResult> {
        let mut guard = BROWSER.write().await;
        if let Some(instance) = guard.take() {
            drop(instance.browser);
            instance.handle.abort();
            tracing::info!("🌐 Browser closed");
            Ok(ToolResult::success("✅ Browser closed"))
        } else {
            Ok(ToolResult::success("Browser was not running"))
        }
    }
}
