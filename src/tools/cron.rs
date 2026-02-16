//! Cron/scheduler tool for reminders and scheduled tasks

use super::{Tool, ToolResult, ToolDefinition, ToolParameter};
use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use chrono::{DateTime, Utc, Duration};

/// A scheduled job
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CronJob {
    pub id: String,
    pub text: String,
    pub run_at: DateTime<Utc>,
    pub user_id: i64,
    pub created_at: DateTime<Utc>,
    pub fired: bool,
}

/// Cron job store
#[derive(Default)]
pub struct CronStore {
    jobs: Arc<RwLock<Vec<CronJob>>>,
}

impl CronStore {
    pub fn new() -> Self {
        Self {
            jobs: Arc::new(RwLock::new(Vec::new())),
        }
    }
    
    pub async fn add(&self, job: CronJob) {
        let mut jobs = self.jobs.write().await;
        jobs.push(job);
    }
    
    pub async fn list(&self, user_id: i64) -> Vec<CronJob> {
        let jobs = self.jobs.read().await;
        jobs.iter()
            .filter(|j| j.user_id == user_id && !j.fired)
            .cloned()
            .collect()
    }
    
    pub async fn remove(&self, job_id: &str) -> bool {
        let mut jobs = self.jobs.write().await;
        let len_before = jobs.len();
        jobs.retain(|j| j.id != job_id);
        jobs.len() < len_before
    }
    
    pub async fn get_due_jobs(&self) -> Vec<CronJob> {
        let now = Utc::now();
        let mut jobs = self.jobs.write().await;
        let mut due = Vec::new();
        
        for job in jobs.iter_mut() {
            if !job.fired && job.run_at <= now {
                job.fired = true;
                due.push(job.clone());
            }
        }
        
        due
    }
    
    pub fn jobs_ref(&self) -> Arc<RwLock<Vec<CronJob>>> {
        self.jobs.clone()
    }
}

/// Tool for adding reminders/scheduled tasks
pub struct CronAddTool {
    store: Arc<CronStore>,
    user_id: Arc<RwLock<i64>>,
}

impl CronAddTool {
    pub fn new(store: Arc<CronStore>) -> Self {
        Self {
            store,
            user_id: Arc::new(RwLock::new(0)),
        }
    }
    
    pub fn user_id_ref(&self) -> Arc<RwLock<i64>> {
        self.user_id.clone()
    }
}

#[async_trait]
impl Tool for CronAddTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "cron_add".to_string(),
            description: "Schedule a reminder or task. Use for 'remind me in X minutes' or 'at 3pm do Y'".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "text".to_string(),
                    description: "Reminder text / what to do".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
                ToolParameter {
                    name: "delay_minutes".to_string(),
                    description: "Minutes from now to fire (e.g., 30 for 'in 30 minutes')".to_string(),
                    param_type: "number".to_string(),
                    required: false,
                },
                ToolParameter {
                    name: "delay_hours".to_string(),
                    description: "Hours from now to fire".to_string(),
                    param_type: "number".to_string(),
                    required: false,
                },
            ],
        }
    }
    
    async fn execute(&self, args: HashMap<String, Value>) -> Result<ToolResult> {
        let text = args.get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing text parameter"))?;
        
        let delay_minutes = args.get("delay_minutes")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        
        let delay_hours = args.get("delay_hours")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        
        let total_minutes = delay_minutes + delay_hours * 60;
        
        if total_minutes <= 0 {
            return Ok(ToolResult::error("Please specify delay_minutes or delay_hours".to_string()));
        }
        
        let run_at = Utc::now() + Duration::minutes(total_minutes);
        let user_id = *self.user_id.read().await;
        let job_id = format!("job_{}", Utc::now().timestamp_millis());
        
        let job = CronJob {
            id: job_id.clone(),
            text: text.to_string(),
            run_at,
            user_id,
            created_at: Utc::now(),
            fired: false,
        };
        
        self.store.add(job).await;
        
        Ok(ToolResult::success(format!(
            "Reminder set! ID: {}\nWill fire at: {} (in {} minutes)",
            job_id,
            run_at.format("%Y-%m-%d %H:%M:%S UTC"),
            total_minutes
        )))
    }
}

/// Tool for listing scheduled reminders
pub struct CronListTool {
    store: Arc<CronStore>,
    user_id: Arc<RwLock<i64>>,
}

impl CronListTool {
    pub fn new(store: Arc<CronStore>, user_id: Arc<RwLock<i64>>) -> Self {
        Self { store, user_id }
    }
}

#[async_trait]
impl Tool for CronListTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "cron_list".to_string(),
            description: "List all pending reminders/scheduled tasks".to_string(),
            parameters: vec![],
        }
    }
    
    async fn execute(&self, _args: HashMap<String, Value>) -> Result<ToolResult> {
        let user_id = *self.user_id.read().await;
        let jobs = self.store.list(user_id).await;
        
        if jobs.is_empty() {
            return Ok(ToolResult::success("No pending reminders.".to_string()));
        }
        
        let list: Vec<String> = jobs.iter().map(|j| {
            format!("- **{}**: {} (fires at {})", 
                j.id, j.text, j.run_at.format("%Y-%m-%d %H:%M UTC"))
        }).collect();
        
        Ok(ToolResult::success(format!("Pending reminders:\n{}", list.join("\n"))))
    }
}

/// Tool for removing a scheduled reminder
pub struct CronRemoveTool {
    store: Arc<CronStore>,
}

impl CronRemoveTool {
    pub fn new(store: Arc<CronStore>) -> Self {
        Self { store }
    }
}

#[async_trait]
impl Tool for CronRemoveTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "cron_remove".to_string(),
            description: "Remove/cancel a scheduled reminder by ID".to_string(),
            parameters: vec![
                ToolParameter {
                    name: "job_id".to_string(),
                    description: "The job ID to remove".to_string(),
                    param_type: "string".to_string(),
                    required: true,
                },
            ],
        }
    }
    
    async fn execute(&self, args: HashMap<String, Value>) -> Result<ToolResult> {
        let job_id = args.get("job_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Missing job_id parameter"))?;
        
        if self.store.remove(job_id).await {
            Ok(ToolResult::success(format!("Reminder {} removed.", job_id)))
        } else {
            Ok(ToolResult::error(format!("Reminder {} not found.", job_id)))
        }
    }
}
