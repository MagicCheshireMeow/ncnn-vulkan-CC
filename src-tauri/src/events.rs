

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter};


pub const H3_EVENT_CHANNEL: &str = "h3-event";


pub const KIND_TASK_STATE: &str = "task_state";
pub const KIND_PROGRESS: &str = "progress";
pub const KIND_TOAST: &str = "toast";
pub const KIND_VERIFY_PROGRESS: &str = "verify_progress";
pub const KIND_CHECK_STATE: &str = "check_state";
pub const KIND_PROMPT: &str = "prompt";
pub const KIND_UI_COMMAND: &str = "ui_command";
pub const KIND_WINDOW_TRANSPARENCY: &str = "window_transparency";
pub const KIND_WINDOW_STATE: &str = "window_state";


fn now_ts() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}


#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct H3Event<T>
where
    T: Serialize,
{
    pub kind: String,
    pub payload: T,
    pub ts: f64,
}

impl<T: Serialize> H3Event<T> {

    pub fn new(kind: impl Into<String>, payload: T) -> Self {
        Self {
            kind: kind.into(),
            payload,
            ts: now_ts(),
        }
    }
}


#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TaskSnapshot {
    pub id: String,
    pub kind: String,
    pub version: String,
    pub label: String,
    pub status: String,
    pub downloaded: u64,
    pub total: u64,
    pub percent: u32,
    pub attempt: u32,
    pub error: String,
    pub source: String,
    pub verify: String,
    pub engine: String,
}


#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TaskStatePayload {
    pub id: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    pub task: TaskSnapshot,
}


#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProgressPayload {
    pub id: String,
    pub kind: String,
    pub downloaded: u64,
    pub total: u64,
    pub percent: u32,

    pub speed: i64,
    pub engine: String,
}


#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ToastPayload {
    pub message: String,
}


#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct VerifyProgressPayload {
    pub id: String,
    pub total: u64,
}


#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UiCommand {
    CloseConfirm,
    DismissConfirm,
}


#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UiCommandPayload {
    pub cmd: UiCommand,
    pub token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tray_available: Option<bool>,
}


#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WindowTransparencyPayload {
    pub mode: String,
    pub applied: bool,
    pub supported: bool,
}


#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WindowStatePayload {
    pub state: String,
    pub maximized: bool,
}


pub const POLL_QUEUE_CAPACITY: usize = 512;


#[derive(Debug, Default)]
pub struct EventQueue {
    inner: Mutex<VecDeque<Value>>,
}

impl EventQueue {

    pub fn push(&self, event: Value) {
        let mut queue = self.inner.lock().expect("事件队列污染");
        if queue.len() >= POLL_QUEUE_CAPACITY {
            queue.pop_front();
        }
        queue.push_back(event);
    }


    pub fn drain(&self, limit: usize) -> Vec<Value> {
        let mut queue = self.inner.lock().expect("事件队列污染");
        let count = limit.min(queue.len());
        queue.drain(..count).collect()
    }


    pub fn len(&self) -> usize {
        self.inner.lock().expect("事件队列污染").len()
    }


    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}


#[derive(Debug)]
pub enum EventError {

    BridgeClosed,

    Serialize(serde_json::Error),

    Emit(tauri::Error),
}

impl fmt::Display for EventError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BridgeClosed => f.write_str("事件桥接收端已关闭"),
            Self::Serialize(error) => write!(f, "事件信封序列化失败：{error}"),
            Self::Emit(error) => write!(f, "Tauri 事件发射失败：{error}"),
        }
    }
}

impl std::error::Error for EventError {}

impl From<tauri::Error> for EventError {
    fn from(error: tauri::Error) -> Self {
        Self::Emit(error)
    }
}


#[derive(Debug, Clone)]
pub struct EventBus {
    app: AppHandle,

    queue: Arc<EventQueue>,
}

impl EventBus {

    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            queue: Arc::new(EventQueue::default()),
        }
    }


    pub fn app(&self) -> &AppHandle {
        &self.app
    }


    fn emit_payload<T: Serialize + Clone>(
        &self,
        kind: &str,
        payload: T,
    ) -> Result<(), EventError> {
        let envelope = H3Event::new(kind, payload);
        let value = serde_json::to_value(&envelope).map_err(EventError::Serialize)?;
        self.queue.push(value);
        self.app.emit(H3_EVENT_CHANNEL, envelope)?;
        Ok(())
    }


    fn emit_envelope(&self, envelope: H3Event<Value>) -> Result<(), EventError> {
        let value = serde_json::to_value(&envelope).map_err(EventError::Serialize)?;
        self.queue.push(value);
        self.app.emit(H3_EVENT_CHANNEL, envelope)?;
        Ok(())
    }


    pub fn drain_events(&self, limit: usize) -> Vec<Value> {
        self.queue.drain(limit)
    }


    pub fn queued_events(&self) -> usize {
        self.queue.len()
    }


    pub fn emit_raw(
        &self,
        kind: impl Into<String>,
        payload: Value,
    ) -> Result<(), EventError> {
        self.emit_payload(&kind.into(), payload)
    }


    pub fn emit_task_state(&self, payload: TaskStatePayload) -> Result<(), EventError> {
        self.emit_payload(KIND_TASK_STATE, payload)
    }


    pub fn emit_progress(&self, payload: ProgressPayload) -> Result<(), EventError> {
        self.emit_payload(KIND_PROGRESS, payload)
    }


    pub fn emit_toast(&self, payload: ToastPayload) -> Result<(), EventError> {
        self.emit_payload(KIND_TOAST, payload)
    }


    pub fn emit_verify_progress(
        &self,
        payload: VerifyProgressPayload,
    ) -> Result<(), EventError> {
        self.emit_payload(KIND_VERIFY_PROGRESS, payload)
    }


    pub fn emit_check_state(&self, state: Value) -> Result<(), EventError> {
        self.emit_payload(KIND_CHECK_STATE, state)
    }


    pub fn emit_prompt(&self, prompt: Value) -> Result<(), EventError> {
        self.emit_payload(KIND_PROMPT, prompt)
    }


    pub fn emit_ui_command(&self, payload: UiCommandPayload) -> Result<(), EventError> {
        self.emit_payload(KIND_UI_COMMAND, payload)
    }


    pub fn emit_window_transparency(
        &self,
        payload: WindowTransparencyPayload,
    ) -> Result<(), EventError> {
        self.emit_payload(KIND_WINDOW_TRANSPARENCY, payload)
    }


    pub fn emit_window_state(&self, payload: WindowStatePayload) -> Result<(), EventError> {
        self.emit_payload(KIND_WINDOW_STATE, payload)
    }


    pub fn channel(&self) -> (EventSender, tauri::async_runtime::JoinHandle<()>) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<H3Event<Value>>();
        let bus = self.clone();


        let handle = tauri::async_runtime::spawn(async move {
            while let Some(event) = rx.recv().await {
                if bus.emit_envelope(event).is_err() {
                    break;
                }
            }
        });
        (EventSender { tx }, handle)
    }
}


#[derive(Debug, Clone)]
pub struct EventSender {
    tx: tokio::sync::mpsc::UnboundedSender<H3Event<Value>>,
}

impl EventSender {

    pub fn put(&self, kind: impl Into<String>, payload: Value) -> Result<(), EventError> {
        self.tx
            .send(H3Event::new(kind, payload))
            .map_err(|_| EventError::BridgeClosed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_task() -> TaskSnapshot {
        TaskSnapshot {
            id: "task-1".to_string(),
            kind: "program".to_string(),
            version: "r123".to_string(),
            label: "程序".to_string(),
            status: "active".to_string(),
            downloaded: 512,
            total: 1024,
            percent: 50,
            attempt: 1,
            error: String::new(),
            source: "modelscope".to_string(),
            verify: "pending".to_string(),
            engine: "video".to_string(),
        }
    }

    #[test]
    fn all_kinds_match_python_literals() {
        assert_eq!(KIND_TASK_STATE, "task_state");
        assert_eq!(KIND_PROGRESS, "progress");
        assert_eq!(KIND_TOAST, "toast");
        assert_eq!(KIND_VERIFY_PROGRESS, "verify_progress");
        assert_eq!(KIND_CHECK_STATE, "check_state");
        assert_eq!(KIND_PROMPT, "prompt");
        assert_eq!(KIND_UI_COMMAND, "ui_command");
        assert_eq!(KIND_WINDOW_TRANSPARENCY, "window_transparency");
        assert_eq!(KIND_WINDOW_STATE, "window_state");
        assert_eq!(H3_EVENT_CHANNEL, "h3-event");
    }

    #[test]
    fn task_state_payload_field_names_and_types() {
        let payload = TaskStatePayload {
            id: "task-1".to_string(),
            status: "active".to_string(),
            engine: Some("video".to_string()),
            task: sample_task(),
        };
        let value = serde_json::to_value(&payload).expect("task_state 序列化失败");
        assert_eq!(
            value,
            json!({
                "id": "task-1",
                "status": "active",
                "engine": "video",
                "task": {
                    "id": "task-1", "kind": "program", "version": "r123",
                    "label": "程序", "status": "active", "downloaded": 512,
                    "total": 1024, "percent": 50, "attempt": 1, "error": "",
                    "source": "modelscope", "verify": "pending", "engine": "video"
                }
            })
        );
        assert!(value["task"]["downloaded"].is_u64());
        assert!(value["task"]["percent"].is_u64());
    }

    #[test]
    fn task_state_omits_engine_like_python_verifying_branch() {
        let payload = TaskStatePayload {
            id: "task-2".to_string(),
            status: "verifying".to_string(),
            engine: None,
            task: sample_task(),
        };
        let value = serde_json::to_value(&payload).expect("task_state 序列化失败");
        assert!(value.get("engine").is_none());
        assert_eq!(value["status"], "verifying");
    }

    #[test]
    fn progress_payload_field_names_and_types() {
        let payload = ProgressPayload {
            id: "task-1".to_string(),
            kind: "models".to_string(),
            downloaded: 768,
            total: 1024,
            percent: 75,
            speed: -12,
            engine: "image".to_string(),
        };
        let value = serde_json::to_value(&payload).expect("progress 序列化失败");
        assert_eq!(
            value,
            json!({
                "id": "task-1", "kind": "models", "downloaded": 768,
                "total": 1024, "percent": 75, "speed": -12, "engine": "image"
            })
        );
        assert!(value["speed"].is_i64());
    }

    #[test]
    fn toast_payload_field_names() {
        let value = serde_json::to_value(ToastPayload {
            message: "已请求取消，进度已保留，可继续下载".to_string(),
        })
        .expect("toast 序列化失败");
        assert_eq!(value, json!({"message": "已请求取消，进度已保留，可继续下载"}));
    }

    #[test]
    fn window_transparency_payload_field_names_and_types() {
        let value = serde_json::to_value(WindowTransparencyPayload {
            mode: "acrylic".to_string(),
            applied: false,
            supported: true,
        })
        .expect("window_transparency 序列化失败");
        assert_eq!(
            value,
            json!({"mode": "acrylic", "applied": false, "supported": true})
        );
        assert!(value["applied"].is_boolean());
        assert!(value["supported"].is_boolean());
    }

    #[test]
    fn window_state_payload_field_names() {
        let value = serde_json::to_value(WindowStatePayload {
            state: "maximized".to_string(),
            maximized: true,
        })
        .expect("window_state 序列化失败");
        assert_eq!(value, json!({"state": "maximized", "maximized": true}));
    }

    #[test]
    fn verify_progress_payload_field_names() {
        let value = serde_json::to_value(VerifyProgressPayload {
            id: "task-9".to_string(),
            total: 4096,
        })
        .expect("verify_progress 序列化失败");
        assert_eq!(value, json!({"id": "task-9", "total": 4096}));
    }

    #[test]
    fn ui_command_serializes_snake_case_cmd() {
        for (cmd, expected) in [
            (UiCommand::CloseConfirm, "close_confirm"),
            (UiCommand::DismissConfirm, "dismiss_confirm"),
        ] {
            let value = serde_json::to_value(UiCommandPayload {
                cmd,
                token: "abc".to_string(),
                tray_available: None,
            })
            .expect("ui_command 序列化失败");
            assert_eq!(value, json!({"cmd": expected, "token": "abc"}));
        }
    }

    #[test]
    fn close_confirm_payload_carries_tray_availability() {
        let value = serde_json::to_value(UiCommandPayload {
            cmd: UiCommand::CloseConfirm,
            token: "abc".to_string(),
            tray_available: Some(false),
        })
        .expect("close_confirm 序列化失败");
        assert_eq!(
            value,
            json!({"cmd": "close_confirm", "token": "abc", "tray_available": false})
        );
    }

    #[test]
    fn envelope_matches_python_put_shape() {
        let event = H3Event::new(
            KIND_TOAST,
            ToastPayload {
                message: "hello".to_string(),
            },
        );
        let value = serde_json::to_value(&event).expect("envelope 序列化失败");
        let map = value.as_object().expect("envelope 必须是对象");
        assert_eq!(map.len(), 3);
        assert_eq!(map["kind"], "toast");
        assert_eq!(map["payload"]["message"], "hello");
        assert!(map["ts"].is_f64());
        assert!(map["ts"].as_f64().expect("ts 必须是浮点秒") > 1_600_000_000.0);
    }

    #[test]
    fn dynamic_payload_goes_through_raw_emitter_shape() {
        let event = H3Event::new(KIND_CHECK_STATE, json!({"checking": true, "engines": {}}));
        let value = serde_json::to_value(&event).expect("check_state 序列化失败");
        assert_eq!(value["kind"], "check_state");
        assert_eq!(value["payload"]["checking"], true);
        assert_eq!(value["payload"]["engines"], json!({}));
    }

    #[test]
    fn poll_queue_is_bounded_and_fifo() {
        let queue = EventQueue::default();
        for i in 0..(POLL_QUEUE_CAPACITY + 10) {
            queue.push(json!({"kind": KIND_PROGRESS, "payload": {"downloaded": i}, "ts": i as f64}));
        }
        assert_eq!(queue.len(), POLL_QUEUE_CAPACITY);
        let drained = queue.drain(POLL_QUEUE_CAPACITY);
        assert_eq!(drained.len(), POLL_QUEUE_CAPACITY);
        assert_eq!(drained[0]["payload"]["downloaded"], 10);
        assert_eq!(
            drained[POLL_QUEUE_CAPACITY - 1]["payload"]["downloaded"],
            (POLL_QUEUE_CAPACITY + 9) as u64
        );
        assert!(queue.is_empty());
    }

    #[test]
    fn task_state_envelope_uses_kind_not_channel_name() {


        let envelope = H3Event::new(
            KIND_TASK_STATE,
            json!({"id": "task-1", "task": sample_task()}),
        );
        let value = serde_json::to_value(&envelope).expect("task_state 信封序列化失败");
        assert_eq!(value["kind"], "task_state");
        assert_ne!(value["kind"], H3_EVENT_CHANNEL);
        assert_eq!(value["payload"]["task"]["id"], "task-1");
    }

    #[test]
    fn poll_queue_drain_respects_limit_and_keeps_remainder() {
        let queue = EventQueue::default();
        for i in 0..5 {
            queue.push(json!({"kind": KIND_PROGRESS, "payload": {"downloaded": i}, "ts": i as f64}));
        }
        let first = queue.drain(2);
        assert_eq!(first.len(), 2);
        assert_eq!(first[0]["payload"]["downloaded"], 0);
        assert_eq!(first[1]["payload"]["downloaded"], 1);
        assert_eq!(queue.len(), 3);
        let rest = queue.drain(99);
        assert_eq!(rest.len(), 3);
        assert_eq!(rest[0]["payload"]["downloaded"], 2);
    }
}
