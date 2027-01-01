

use serde_json::{json, Value};
use tauri::State;

use crate::commands::fs;
use crate::AppState;

#[tauri::command(rename = "buildCommand")]
pub fn build_command(cfg: Value, state: State<'_, AppState>) -> Value {
    let engine = cfg.get("engine").and_then(Value::as_str).unwrap_or("video");
    let e = match crate::engine::engine_key(engine) {
        "image" => crate::engine::Engine::Image,
        _ => crate::engine::Engine::Video,
    };

    let resolved = crate::commands::app::resolve_cli_state(state.inner(), e.key());
    crate::commands::build::build_command(e, &cfg, &resolved.exe).to_value()
}

#[tauri::command(rename = "browseConfig")]
pub fn browse_config(state: State<'_, AppState>) -> Value {

    let last = state.config_store.get("fileBrowser.lastDir", json!(""));
    let dir = last.as_str().unwrap_or("");
    fs::browse_config(dir)
}

#[tauri::command(rename = "listDir")]
pub fn list_dir(path: String, filter_key: String, _state: State<'_, AppState>) -> Value {
    fs::list_dir(&path, &filter_key)
}

#[tauri::command(rename = "normalizePath")]
pub fn normalize_path(raw: String, _state: State<'_, AppState>) -> Value {
    fs::normalize_path_cmd(&raw)
}

#[tauri::command(rename = "rememberDir")]
pub fn remember_dir(path: String, state: State<'_, AppState>) -> Value {
    let Some(normalized) = fs::remember_dir_path(&path) else {
        return json!({"ok": false, "errors": ["目录为空"]});
    };
    let saved = state.config_store.patch("fileBrowser", "lastDir", &json!(normalized));
    if saved.get("ok").and_then(Value::as_bool) == Some(true) {
        json!({"ok": true})
    } else {
        saved
    }
}

#[tauri::command(rename = "pickFiles")]
pub fn pick_files(filter_key: String, multiple: bool, window: tauri::WebviewWindow, _state: State<'_, AppState>) -> Value {
    fs::pick_files(&filter_key, multiple, Some(&window))
}

#[tauri::command(rename = "pickFolder")]
pub fn pick_folder(window: tauri::WebviewWindow, _state: State<'_, AppState>) -> Value {
    fs::pick_folder(Some(&window))
}

#[tauri::command(rename = "pickSaveFile")]
pub fn pick_save_file(default_name: String, window: tauri::WebviewWindow, _state: State<'_, AppState>) -> Value {
    fs::pick_save_file(&default_name, Some(&window))
}


pub const COMMAND_NAMES: &[&str] = &[
    "buildCommand", "browseConfig", "listDir", "normalizePath", "rememberDir",
    "pickFiles", "pickFolder", "pickSaveFile",
];
