

use std::time::{SystemTime, UNIX_EPOCH};

use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::engine::{engine_key, Engine};


#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueStatus {

    Queued,

    Running,

    Paused,

    Stopped,

    Succeeded,

    Failed,
}

impl QueueStatus {

    pub fn as_str(self) -> &'static str {
        match self {
            QueueStatus::Queued => "queued",
            QueueStatus::Running => "running",
            QueueStatus::Paused => "paused",
            QueueStatus::Stopped => "stopped",
            QueueStatus::Succeeded => "succeeded",
            QueueStatus::Failed => "failed",
        }
    }


    pub fn from_str(raw: &str) -> Self {
        match raw {
            "queued" => QueueStatus::Queued,
            "running" => QueueStatus::Running,
            "paused" => QueueStatus::Paused,
            "stopped" => QueueStatus::Stopped,
            "succeeded" => QueueStatus::Succeeded,
            _ => QueueStatus::Failed,
        }
    }


    pub fn is_terminal(self) -> bool {
        matches!(self, QueueStatus::Succeeded | QueueStatus::Failed)
    }


    pub fn is_active(self) -> bool {
        matches!(self, QueueStatus::Queued | QueueStatus::Running)
    }


    pub fn is_deferred(self) -> bool {
        matches!(self, QueueStatus::Paused | QueueStatus::Stopped)
    }
}


pub fn now_ts() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}


pub fn engine_from_cfg(cfg: &Value) -> String {
    engine_key(cfg.get("engine").and_then(Value::as_str).unwrap_or("video")).to_string()
}


pub fn prompt_from_cfg(cfg: &Value) -> String {
    if let Some(text) = cfg.get("prompt").and_then(Value::as_str) {
        if !text.trim().is_empty() {
            return text.trim().to_string();
        }
    }
    if let Some(prompts) = cfg.get("prompts").and_then(Value::as_array) {
        for item in prompts {
            if let Some(text) = item.as_str() {
                if !text.trim().is_empty() {
                    return text.trim().to_string();
                }
            }
        }
    }
    if let Some(text) = cfg.get("prompts").and_then(Value::as_str) {
        if !text.trim().is_empty() {
            return text.trim().to_string();
        }
    }
    String::new()
}


pub fn make_display_name(cfg: &Value, engine: &str, created_at: f64) -> String {
    let label = Engine::from_key(engine).label();
    let prompt = prompt_from_cfg(cfg);
    let chars: Vec<char> = prompt.chars().collect();
    if chars.is_empty() {

        let seconds = if created_at.is_finite() && created_at > 0.0 {
            created_at
        } else {
            now_ts()
        };
        let hhmmss = Local::now()
            .checked_add_signed(chrono::Duration::seconds(
                (seconds - now_ts()).max(-86_400.0) as i64,
            ))
            .unwrap_or_else(Local::now)
            .format("%H:%M:%S")
            .to_string();
        return format!("{} · {}", label, hhmmss);
    }
    if chars.len() <= 20 {
        format!("{} · {}", label, prompt)
    } else {
        let short: String = chars[..20].iter().collect();
        format!("{} · {}…", label, short)
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueTask {

    pub id: String,

    pub engine: String,

    pub status: QueueStatus,

    pub snapshot: Value,

    #[serde(rename = "displayName")]
    pub display_name: String,

    #[serde(rename = "createdAt")]
    pub created_at: f64,

    #[serde(rename = "pausedAt")]
    pub paused_at: Option<f64>,

    #[serde(rename = "finishReason")]
    pub finish_reason: Option<String>,

    pub error: String,
}

impl QueueTask {

    pub fn from_cfg(cfg: &Value, id: String, created_at: f64) -> Self {
        let engine = engine_from_cfg(cfg);
        let display_name = make_display_name(cfg, &engine, created_at);
        Self {
            id,
            engine,
            status: QueueStatus::Queued,
            snapshot: cfg.clone(),
            display_name,
            created_at,
            paused_at: None,
            finish_reason: None,
            error: String::new(),
        }
    }


    pub fn to_dto(&self, seq: usize) -> Value {
        json!({
            "seq": seq,
            "id": self.id,
            "engine": self.engine,
            "status": self.status.as_str(),
            "snapshot": self.snapshot,
            "displayName": self.display_name,
            "createdAt": self.created_at,
            "pausedAt": self.paused_at,
            "finishReason": self.finish_reason,
            "error": self.error
        })
    }
}


#[derive(Debug, Clone, Default)]
pub struct QueueState {

    pub tasks: Vec<QueueTask>,

    pub interrupted_restored: usize,
}

impl QueueState {

    pub fn find(&self, id: &str) -> Option<usize> {
        self.tasks.iter().position(|task| task.id == id)
    }
}
