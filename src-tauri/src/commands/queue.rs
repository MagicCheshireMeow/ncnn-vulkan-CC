

use std::sync::atomic::Ordering;

use serde_json::{json, Value};
use tauri::State;

use crate::AppState;


#[tauri::command(rename = "queueEnqueue")]
pub fn queue_enqueue(cfg: Value, state: State<'_, AppState>) -> Value {
    let result = state.queue.enqueue(cfg);
    crate::queue::driver::notify();
    result
}


#[tauri::command(rename = "queueList")]
pub fn queue_list(state: State<'_, AppState>) -> Value {
    let mut result = state.queue.list();
    if let Some(object) = result.as_object_mut() {
        let controller = if state.queue_driver_active.load(Ordering::SeqCst) {
            "backend"
        } else {
            "frontend"
        };
        object.insert("controller".to_string(), json!(controller));
        object.insert(
            "trayAvailable".to_string(),
            json!(state.tray_available.load(Ordering::SeqCst)),
        );
    }
    result
}


#[tauri::command(rename = "queuePause")]
pub fn queue_pause(task_id: String, state: State<'_, AppState>) -> Value {
    let result = state.queue.pause(&task_id);
    crate::queue::driver::notify();
    result
}


#[tauri::command(rename = "queueResume")]
pub fn queue_resume(task_id: String, state: State<'_, AppState>) -> Value {
    let result = state.queue.resume(&task_id);
    crate::queue::driver::notify();
    result
}


#[tauri::command(rename = "queueStopTask")]
pub fn queue_stop_task(task_id: String, state: State<'_, AppState>) -> Value {
    let result = state.queue.stop_task(&task_id);
    crate::queue::driver::notify();
    result
}


#[tauri::command(rename = "queueDelete")]
pub fn queue_delete(task_id: String, state: State<'_, AppState>) -> Value {
    let result = state.queue.delete(&task_id);
    crate::queue::driver::notify();
    result
}


#[tauri::command(rename = "queueMove")]
pub fn queue_move(task_id: String, delta: i32, state: State<'_, AppState>) -> Value {
    let result = state.queue.move_task(&task_id, delta);
    crate::queue::driver::notify();
    result
}


#[tauri::command(rename = "queueReorder")]
pub fn queue_reorder(task_id: String, to_index: usize, state: State<'_, AppState>) -> Value {
    let result = state.queue.reorder(&task_id, to_index);
    crate::queue::driver::notify();
    result
}


#[tauri::command(rename = "queueNext")]
pub fn queue_next(state: State<'_, AppState>) -> Value {
    state.queue.next()
}


#[tauri::command(rename = "queueFinish")]
pub fn queue_finish(
    task_id: String,
    code: i32,
    reason: String,
    state: State<'_, AppState>,
) -> Value {
    state.queue.finish(&task_id, code, &reason)
}


#[tauri::command(rename = "queueClearFinished")]
pub fn queue_clear_finished(state: State<'_, AppState>) -> Value {
    state.queue.clear_finished()
}


pub const COMMAND_NAMES: &[&str] = &[
    "queueEnqueue",
    "queueList",
    "queuePause",
    "queueResume",
    "queueStopTask",
    "queueDelete",
    "queueMove",
    "queueReorder",
    "queueNext",
    "queueFinish",
    "queueClearFinished",
];
