//! Memory tools:
//! - memory_search: searches through MEMORY.md and memory/*.md (optionally vector search)
//! - memory_get: fetch a safe snippet from a memory file
//! - memory_append: append a note to MEMORY.md or today's daily memory file
//! - memory_index_build: build/update a vector index for MEMORY.md for semantic search

use super::{Tool, ToolDefinition, ToolParameter, ToolResult};
use crate::memory_index::{MemoryIndex, SearchHit};
use anyhow::Result;
use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tokio::fs;

pub struct MemorySearchTool {
    workspace: PathBuf,
}

pub struct MemoryGetTool {
    workspace: PathBuf,
}

pub struct MemoryAppendTool {
    workspace: PathBuf,
}

pub struct MemoryIndexBuildTool {
    workspace: PathBuf,
}

impl MemorySearchTool {
    pub fn new(workspace: impl Into<PathBuf>) -> Self {
        Self { workspace: workspace.into() }
    }
}

impl MemoryGetTool {
    pub fn new(workspace: impl Into<PathBuf>) -> Self {
        Self { workspace: workspace.into() }
    }
}

impl MemoryAppendTool {
    pub fn new(workspace: impl Into<PathBuf>) -> Self {
        Self { workspace: workspace.into() }
    }
}

impl MemoryIndexBuildTool {
    pub fn new(workspace: impl Into<PathBuf>) -> Self {
        Self { workspace: workspace.into() }
    }
}

fn resolve_memory_path(workspace: &Path, requested: &str) -> Result<PathBuf> {
    let requested = requested.trim();
    if requested.is_empty() {
        return Err(anyhow::anyhow!("path is required"));
    }

    if requested == "MEMORY.md" {
        return Ok(workspace.join("MEMORY.md"));
    }

    let requested = requested.replace('\\', "/");
    if !requested.starts_with("memory/") {
        return Err(anyhow::anyhow!("Only MEMORY.md or memory/*.md are allowed"));
    }

    let p = PathBuf::from(&requested);
    if p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(anyhow::anyhow!("Parent path (..) is not allowed"));
    }

    Ok(workspace.join(p))
}

fn format_vector_hits(hits: &[SearchHit]) -> String {
    let mut out = Vec::new();
    for h in hits {
        out.push(format!(
            "**{}** (lines {}-{}, score {:.3})\n```\n{}\n```",
            h.path, h.start_line, h.end_line, h.score, h.text
        ));
    }
    out.join("\n\n")
}

async fn embed_text(provider: &str, api_key: &str, model: &str, input: &str) -> Result<Vec<f32>> {
    match provider {
        "openai" => {
            #[derive(serde::Serialize)]
            struct Req<'a> {
                model: &'a str,
                input: &'a str,
            }
            #[derive(serde::Deserialize)]
            struct Resp {
                data: Vec<Item>,
            }
            #[derive(serde::Deserialize)]
            struct Item {
                embedding: Vec<f32>,
            }

            let client = reqwest::Client::new();
            let resp = client
                .post("https://api.openai.com/v1/embeddings")
                .bearer_auth(api_key)
                .json(&Req { model, input })
                .send()
                .await?
                .error_for_status()?;

            let r: Resp = resp.json().await?;
            r.data
                .into_iter()
                .next()
                .map(|x| x.embedding)
                .ok_or_else(|| anyhow::anyhow!("No embedding returned"))
        }
        "gemini" => {
            // Generative Language API embeddings
            // POST https://generativelanguage.googleapis.com/v1beta/models/{model}:embedContent?key=API_KEY
            #[derive(serde::Serialize)]
            struct Req<'a> {
                content: Content<'a>,
            }
            #[derive(serde::Serialize)]
            struct Content<'a> {
                parts: Vec<Part<'a>>,
            }
            #[derive(serde::Serialize)]
            struct Part<'a> {
                text: &'a str,
            }
            #[derive(serde::Deserialize)]
            struct Resp {
                embedding: Embedding,
            }
            #[derive(serde::Deserialize)]
            struct Embedding {
                values: Vec<f32>,
            }

            let url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{}:embedContent?key={}",
                model,
                api_key
            );
            let client = reqwest::Client::new();
            let resp = client
                .post(url)
                .json(&Req {
                    content: Content {
                        parts: vec![Part { text: input }],
                    },
                })
                .send()
                .await?
                .error_for_status()?;

            let r: Resp = resp.json().await?;
            Ok(r.embedding.values)
        }
        _ => Err(anyhow::anyhow!("Unknown embed provider: {}", provider)),
    }
}

/// Chunk a markdown file into (start_line, end_line, text) chunks.
fn chunk_markdown(lines: &[&str], max_chars: usize, max_lines: usize) -> Vec<(i64, i64, String)> {
    let mut out = Vec::new();
    let mut buf: Vec<&str> = Vec::new();
    let mut start_line: i64 = 1;

    let mut push_buf = |out: &mut Vec<(i64, i64, String)>, start: i64, end: i64, buf: &mut Vec<&str>| {
        let text = buf.join("\n").trim().to_string();
        if !text.is_empty() {
            out.push((start, end, text));
        }
        buf.clear();
    };

    for (i, line) in lines.iter().enumerate() {
        let ln = (i as i64) + 1;
        let is_break = line.trim().is_empty();

        if buf.is_empty() {
            start_line = ln;
        }
        buf.push(line);

        let curr = buf.join("\n");
        let too_big = curr.len() >= max_chars || buf.len() >= max_lines;

        if is_break || too_big {
            push_buf(&mut out, start_line, ln, &mut buf);
        }
    }

    if !buf.is_empty() {
        let end = lines.len() as i64;
        let text = buf.join("\n").trim().to_string();
        if !text.is_empty() {
            out.push((start_line, end, text));
        }
    }

    out
}

// ================= memory_search =================

#[async_trait]
impl Tool for MemorySearchTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "memory_search".to_string(),
            description: "Search through MEMORY.md and memory/*.md files for relevant context".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "query".to_string(),
                    description: "Search query".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
                ToolParameter {
                    name: "max_results".to_string(),
                    description: "Maximum number of results (default 5)".to_string(),
                    param_type: "number".to_string(),
                    required: false,
                },
            ],
        }
    }

    async fn execute(&self, args: HashMap<String, Value>) -> Result<ToolResult> {
        let query_raw = args
            .get("query")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing query parameter"))?;
        let query = query_raw.to_lowercase();

        let max_results = args
            .get("max_results")
            .and_then(|v| v.as_u64())
            .unwrap_or(5) as usize;

        // Vector search path (accuracy-first)
        if std::env::var("MINICLAW_MEMORY_VECTOR").ok().as_deref() == Some("1") {
            let provider = std::env::var("MINICLAW_EMBED_PROVIDER").unwrap_or_else(|_| "gemini".to_string());
            let api_env = if provider == "openai" { "OPENAI_API_KEY" } else { "GEMINI_API_KEY" };
            if let Ok(api_key) = std::env::var(api_env) {
                let embed_model = std::env::var("MINICLAW_EMBED_MODEL")
                    .unwrap_or_else(|_| if provider == "openai" { "text-embedding-3-small".to_string() } else { "gemini-embedding-001".to_string() });
                let index = MemoryIndex::new(&self.workspace);
                if index.db_path().exists() {
                    tracing::info!(
                        "🧠 memory_search: using vector index db={} provider={} model={}",
                        index.db_path().display(),
                        provider,
                        embed_model
                    );
                    let conn = index.open()?;
                    let qvec = embed_text(&provider, &api_key, &embed_model, query_raw).await?;
                    let hits = index.search_cosine(&conn, &qvec, max_results)?;
                    tracing::info!(
                        "🧠 memory_search: vector hits={} top_score={}",
                        hits.len(),
                        hits.first().map(|h| format!("{:.3}", h.score)).unwrap_or_else(|| "n/a".to_string())
                    );
                    if !hits.is_empty() {
                        return Ok(ToolResult::success(format_vector_hits(&hits)));
                    }
                }
            }
        }

        // Fallback: keyword search in markdown files
        let mut results = Vec::new();

        // Search MEMORY.md
        let memory_file = self.workspace.join("MEMORY.md");
        if memory_file.exists() {
            if let Some(matches) = search_file(&memory_file, &query).await {
                results.extend(matches);
            }
        }

        // Search memory/*.md
        let memory_dir = self.workspace.join("memory");
        if memory_dir.exists() {
            if let Ok(mut entries) = fs::read_dir(&memory_dir).await {
                while let Ok(Some(entry)) = entries.next_entry().await {
                    let path = entry.path();
                    if path.extension().map(|e| e == "md").unwrap_or(false) {
                        if let Some(matches) = search_file(&path, &query).await {
                            results.extend(matches);
                        }
                    }
                }
            }
        }

        if results.is_empty() {
            return Ok(ToolResult::success(
                "No matching results found in memory files.".to_string(),
            ));
        }

        results.sort_by(|a, b| b.score.cmp(&a.score));
        results.truncate(max_results);

        let output: Vec<String> = results
            .iter()
            .map(|r| {
                format!(
                    "**{}** (lines {}-{})\n```\n{}\n```",
                    r.file, r.start_line, r.end_line, r.content
                )
            })
            .collect();

        Ok(ToolResult::success(output.join("\n\n")))
    }
}

struct SearchResult {
    file: String,
    start_line: usize,
    end_line: usize,
    content: String,
    score: usize,
}

async fn search_file(path: &Path, query: &str) -> Option<Vec<SearchResult>> {
    let content = fs::read_to_string(path).await.ok()?;
    let file_name = path.file_name()?.to_string_lossy().to_string();

    let lines: Vec<&str> = content.lines().collect();
    let query_terms: Vec<&str> = query.split_whitespace().collect();

    let mut results: Vec<SearchResult> = Vec::new();
    let context_lines = 3;

    for (i, line) in lines.iter().enumerate() {
        let line_lower = line.to_lowercase();
        let score: usize = query_terms
            .iter()
            .filter(|term| line_lower.contains(**term))
            .count();

        if score > 0 {
            let start = i.saturating_sub(context_lines);
            let end = (i + context_lines + 1).min(lines.len());

            if let Some(last) = results.last_mut() {
                if start + 1 <= last.end_line {
                    last.end_line = end;
                    last.content = lines[last.start_line - 1..end].join("\n");
                    last.score += score;
                    continue;
                }
            }

            results.push(SearchResult {
                file: file_name.clone(),
                start_line: start + 1,
                end_line: end,
                content: lines[start..end].join("\n"),
                score,
            });
        }
    }

    if results.is_empty() { None } else { Some(results) }
}

// ================= memory_get =================

#[async_trait]
impl Tool for MemoryGetTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "memory_get".to_string(),
            description: "Read a snippet from MEMORY.md or memory/*.md. Use after memory_search to fetch exact lines.".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "path".to_string(),
                    description: "File path: MEMORY.md or memory/YYYY-MM-DD.md".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
                ToolParameter {
                    name: "from".to_string(),
                    description: "Start line (1-indexed). Defaults to 1".to_string(),
                    param_type: "number".to_string(),
                    required: false,
                },
                ToolParameter {
                    name: "lines".to_string(),
                    description: "Number of lines to read. Defaults to 40".to_string(),
                    param_type: "number".to_string(),
                    required: false,
                },
            ],
        }
    }

    async fn execute(&self, args: HashMap<String, Value>) -> Result<ToolResult> {
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing path parameter"))?;

        let from = args.get("from").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
        let lines = args.get("lines").and_then(|v| v.as_u64()).unwrap_or(40) as usize;

        let full_path = resolve_memory_path(&self.workspace, path)?;
        if !full_path.exists() {
            return Ok(ToolResult::error(format!(
                "File not found: {}",
                full_path.display()
            )));
        }

        let content = fs::read_to_string(&full_path).await?;
        let all_lines: Vec<&str> = content.lines().collect();
        if all_lines.is_empty() {
            return Ok(ToolResult::success("(empty file)"));
        }

        let start_idx = from.saturating_sub(1).min(all_lines.len());
        let end_idx = (start_idx + lines).min(all_lines.len());
        let snippet = all_lines[start_idx..end_idx].join("\n");

        Ok(ToolResult::success(format!(
            "**{}** (lines {}-{})\n```\n{}\n```",
            path,
            from,
            end_idx,
            snippet
        )))
    }
}

// ================= memory_append =================

#[async_trait]
impl Tool for MemoryAppendTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "memory_append".to_string(),
            description: "Append a note to MEMORY.md or today's daily memory file under memory/YYYY-MM-DD.md".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "text".to_string(),
                    description: "Text to append".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
                ToolParameter {
                    name: "path".to_string(),
                    description: "Optional: MEMORY.md or memory/YYYY-MM-DD.md. Default: today's daily memory file".to_string(),
                    param_type: "string".to_string(),
                    required: false,
                },
            ],
        }
    }

    async fn execute(&self, args: HashMap<String, Value>) -> Result<ToolResult> {
        let text = args
            .get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing text parameter"))?;

        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
                format!("memory/{}.md", today)
            });

        let full_path = resolve_memory_path(&self.workspace, &path)?;
        if let Some(parent) = full_path.parent() {
            let _ = fs::create_dir_all(parent).await;
        }

        let stamp = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S UTC");
        let entry = format!("\n- [{}] {}\n", stamp, text.trim());

        use tokio::io::AsyncWriteExt;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&full_path)
            .await?;
        file.write_all(entry.as_bytes()).await?;

        Ok(ToolResult::success(format!("✅ Appended to {}", path)))
    }
}

// ================= memory_index_build =================

#[async_trait]
impl Tool for MemoryIndexBuildTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "memory_index_build".to_string(),
            description: "Build/update the vector index for MEMORY.md to enable semantic memory_search (requires MINICLAW_MEMORY_VECTOR=1 and GEMINI_API_KEY or OPENAI_API_KEY depending on MINICLAW_EMBED_PROVIDER).".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "path".to_string(),
                    description: "Optional: file to index (default MEMORY.md). Only MEMORY.md is recommended.".to_string(),
                    param_type: "string".to_string(),
                    required: false,
                },
            ],
        }
    }

    async fn execute(&self, args: HashMap<String, Value>) -> Result<ToolResult> {
        let provider = std::env::var("MINICLAW_EMBED_PROVIDER").unwrap_or_else(|_| "gemini".to_string());
        let api_env = if provider == "openai" { "OPENAI_API_KEY" } else { "GEMINI_API_KEY" };
        let api_key = std::env::var(api_env)
            .map_err(|_| anyhow::anyhow!("{} not set", api_env))?;
        let embed_model = std::env::var("MINICLAW_EMBED_MODEL")
            .unwrap_or_else(|_| if provider == "openai" { "text-embedding-3-small".to_string() } else { "gemini-embedding-001".to_string() });

        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or("MEMORY.md");

        let full_path = resolve_memory_path(&self.workspace, path)?;
        if !full_path.exists() {
            return Ok(ToolResult::error(format!(
                "File not found: {}",
                full_path.display()
            )));
        }

        let content = fs::read_to_string(&full_path).await?;
        let lines: Vec<&str> = content.lines().collect();
        let chunks = chunk_markdown(&lines, 1200, 40);
        let scanned = chunks.len();

        let index = MemoryIndex::new(&self.workspace);
        tracing::info!(
            "🧠 memory_index_build: db={} provider={} model={}",
            index.db_path().display(),
            provider,
            embed_model
        );
        let conn = index.open()?;

        let mut updated = 0usize;
        let mut embedded = 0usize;

        for (start, end, text) in chunks {
            let (chunk_id, changed) = index.upsert_chunk(&conn, path, start, end, &text)?;
            if changed {
                updated += 1;
                let vec = embed_text(&provider, &api_key, &embed_model, &text).await?;
                index.set_embedding(&conn, chunk_id, &embed_model, &vec)?;
                embedded += 1;
            }
        }

        tracing::info!(
            "🧠 memory_index_build: scanned={} updated={} embedded={}",
            scanned,
            updated,
            embedded
        );

        Ok(ToolResult::success(format!(
            "✅ Index built: {} chunks scanned, {} updated, {} embedded. DB: {}",
            scanned,
            updated,
            embedded,
            index.db_path().display()
        )))
    }
}
