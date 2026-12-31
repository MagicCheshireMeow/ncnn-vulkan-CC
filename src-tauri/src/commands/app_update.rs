

use serde_json::{json, Value};
use tauri::{AppHandle, State};

use crate::AppState;

#[tauri::command(rename = "appUpdateStatus")]
pub fn app_update_status(state: State<'_, AppState>) -> Value {
    crate::gui_update::status_value(&state.gui_update)
}

#[tauri::command(rename = "appUpdateCheck")]
pub async fn app_update_check(state: State<'_, AppState>) -> Result<Value, String> {
    let updater = state.gui_update.clone();
    match crate::gui_update::check_for_update(updater.clone()).await {
        Ok(_) => Ok(json!({"ok": true, "state": updater.snapshot()})),
        Err(err) => Ok(json!({
            "ok": false,
            "errors": [err],
            "state": updater.snapshot()
        })),
    }
}

#[tauri::command(rename = "appUpdateDownload")]
pub fn app_update_download(state: State<'_, AppState>) -> Value {
    let updater = state.gui_update.clone();
    match crate::gui_update::start_download(updater.clone()) {
        Ok(_) => json!({"ok": true, "state": updater.snapshot()}),
        Err(err) => json!({
            "ok": false,
            "errors": [err],
            "state": updater.snapshot()
        }),
    }
}

#[tauri::command(rename = "appUpdateApply")]
pub fn app_update_apply(app: AppHandle, state: State<'_, AppState>) -> Value {
    if state.close_guard.is_busy() {
        return json!({
            "ok": false,
            "errors": ["当前有生成或下载任务正在运行，请等待任务结束后再更新"]
        });
    }
    match crate::gui_update::apply_update(&app, &state.gui_update) {
        Ok(version) => json!({"ok": true, "version": version, "state": state.gui_update.snapshot()}),
        Err(err) => json!({
            "ok": false,
            "errors": [err],
            "state": state.gui_update.snapshot()
        }),
    }
}
