//! Session management

use crate::providers::{Message, Role, ToolCall};
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// A conversation session
#[derive(Debug, Clone)]
pub struct Session {
    pub id: String,
    pub user_id: i64,
    pub messages: Vec<Message>,
    pub model: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Session {
    pub fn new(user_id: i64) -> Self {
        let now = Utc::now();
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            user_id,
            messages: Vec::new(),
            model: None,
            created_at: now,
            updated_at: now,
        }
    }
    
    pub fn add_message(&mut self, role: Role, content: String, image_base64: Option<String>) {
        self.messages.push(Message { 
            role, 
            content,
            tool_calls: None,
            tool_call_id: None,
            image_base64,
        });
        self.updated_at = Utc::now();
    }
    
    pub fn add_message_with_tools(&mut self, role: Role, content: String, tool_calls: Option<Vec<ToolCall>>) {
        self.messages.push(Message { 
            role, 
            content,
            tool_calls,
            tool_call_id: None,
            image_base64: None,
        });
        self.updated_at = Utc::now();
    }
    
    pub fn add_tool_result(&mut self, tool_call_id: String, content: String) {
        self.messages.push(Message { 
            role: Role::User,  // Tool results are sent as user messages with tool_call_id
            content,
            tool_calls: None,
            tool_call_id: Some(tool_call_id),
            image_base64: None,
        });
        self.updated_at = Utc::now();
    }
    
    pub fn set_model(&mut self, model: String) {
        self.model = Some(model);
        self.updated_at = Utc::now();
    }
    
    pub fn clear(&mut self) {
        self.messages.clear();
        self.updated_at = Utc::now();
    }
    
    /// Trim history to max_messages (keeping system message if present)
    pub fn trim(&mut self, max_messages: usize) {
        if self.messages.len() <= max_messages {
            return;
        }
        
        // Check if first message is system
        let has_system = self.messages.first().is_some_and(|m| m.role == Role::System);
        
        if has_system && max_messages > 1 {
            // Keep system message + last (max_messages - 1) messages
            let system = self.messages.remove(0);
            let keep_count = max_messages - 1;
            let start = self.messages.len().saturating_sub(keep_count);
            self.messages = std::iter::once(system)
                .chain(self.messages.drain(start..))
                .collect();
        } else {
            // Just keep last max_messages
            let start = self.messages.len().saturating_sub(max_messages);
            self.messages = self.messages.drain(start..).collect();
        }
    }
}

/// Thread-safe session store
#[derive(Clone)]
pub struct SessionStore {
    sessions: Arc<RwLock<HashMap<i64, Session>>>,
    max_history: usize,
}

impl SessionStore {
    pub fn new(max_history: usize) -> Self {
        Self {
            sessions: Arc::new(RwLock::new(HashMap::new())),
            max_history,
        }
    }
    
    /// Get or create a session for a user
    pub async fn get_or_create(&self, user_id: i64) -> Session {
        let sessions = self.sessions.read().await;
        if let Some(session) = sessions.get(&user_id) {
            return session.clone();
        }
        drop(sessions);
        
        let mut sessions = self.sessions.write().await;
        // Double-check after acquiring write lock
        if let Some(session) = sessions.get(&user_id) {
            return session.clone();
        }
        
        let session = Session::new(user_id);
        sessions.insert(user_id, session.clone());
        session
    }
    
    /// Update a session
    pub async fn update(&self, session: Session) {
        let mut sessions = self.sessions.write().await;
        sessions.insert(session.user_id, session);
    }
    
    /// Add a message to a user's session
    pub async fn add_message(&self, user_id: i64, role: Role, content: String, image_base64: Option<String>) {
        let mut sessions = self.sessions.write().await;
        let session = sessions.entry(user_id).or_insert_with(|| Session::new(user_id));
        session.add_message(role, content, image_base64);
        session.trim(self.max_history);
    }
    
    /// Add a message with tool calls
    pub async fn add_message_with_tools(&self, user_id: i64, role: Role, content: String, tool_calls: Option<Vec<ToolCall>>) {
        let mut sessions = self.sessions.write().await;
        let session = sessions.entry(user_id).or_insert_with(|| Session::new(user_id));
        session.add_message_with_tools(role, content, tool_calls);
        session.trim(self.max_history);
    }
    
    /// Add a tool result
    pub async fn add_tool_result(&self, user_id: i64, tool_call_id: String, content: String) {
        let mut sessions = self.sessions.write().await;
        let session = sessions.entry(user_id).or_insert_with(|| Session::new(user_id));
        session.add_tool_result(tool_call_id, content);
        session.trim(self.max_history);
    }
    
    /// Get messages for a user (for API calls)
    pub async fn get_messages(&self, user_id: i64) -> Vec<Message> {
        let sessions = self.sessions.read().await;
        sessions.get(&user_id).map(|s| s.messages.clone()).unwrap_or_default()
    }
    
    /// Clear a user's session
    pub async fn clear(&self, user_id: i64) {
        let mut sessions = self.sessions.write().await;
        if let Some(session) = sessions.get_mut(&user_id) {
            session.clear();
        }
    }
    
    /// Set model for a user's session
    pub async fn set_model(&self, user_id: i64, model: String) {
        let mut sessions = self.sessions.write().await;
        let session = sessions.entry(user_id).or_insert_with(|| Session::new(user_id));
        session.set_model(model);
    }
    
    /// Get model for a user's session
    pub async fn get_model(&self, user_id: i64) -> Option<String> {
        let sessions = self.sessions.read().await;
        sessions.get(&user_id).and_then(|s| s.model.clone())
    }
    
    /// Remove expired sessions
    pub async fn cleanup(&self, timeout_seconds: u64) {
        if timeout_seconds == 0 {
            return;
        }
        
        let now = Utc::now();
        let mut sessions = self.sessions.write().await;
        sessions.retain(|_, session| {
            let elapsed = now.signed_duration_since(session.updated_at);
            elapsed.num_seconds() < timeout_seconds as i64
        });
    }
    
    /// Get session count
    pub async fn count(&self) -> usize {
        self.sessions.read().await.len()
    }
}
