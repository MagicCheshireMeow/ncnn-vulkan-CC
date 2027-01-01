

use serde_json::{json, Value};
use tauri::utils::config::WindowEffectsConfig;
use tauri::window::{Effect, EffectsBuilder};
use tauri::{AppHandle, Manager, State, WebviewWindow, Window};

use crate::config::{Config, ConfigStore};
use crate::events::{
    ToastPayload, WindowStatePayload, WindowTransparencyPayload,
};
use crate::AppState;


pub const BACKDROP_MODES: [&str; 3] = ["mica", "acrylic", "off"];
pub const BACKDROP_DEFAULT: &str = "mica";


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackdropState {
    pub mode: String,
    pub applied: bool,
    pub supported: bool,
}

impl Default for BackdropState {
    fn default() -> Self {
        Self {
            mode: BACKDROP_DEFAULT.to_string(),
            applied: false,

            supported: true,
        }
    }
}


pub fn normalize_backdrop_mode(raw: &str) -> String {
    let text = raw.trim().to_lowercase();
    if BACKDROP_MODES.contains(&text.as_str()) {
        text
    } else {
        BACKDROP_DEFAULT.to_string()
    }
}

fn backdrop_label(mode: &str) -> &'static str {
    match mode {
        "mica" => "Mica（壁纸模糊）",
        "acrylic" => "亚克力（壁纸与后窗模糊）",
        "off" => "实色（关闭窗口材质）",
        _ => "Mica（壁纸模糊）",
    }
}


fn effects_config(mode: &str) -> Result<Option<WindowEffectsConfig>, String> {
    let effect = match mode {
        "mica" => Some(Effect::Mica),
        "acrylic" => Some(Effect::Acrylic),
        "off" => None,
        other => return Err(format!("未知材质模式: {}", other)),
    };
    Ok(effect.map(|value| EffectsBuilder::new().effect(value).build()))
}


fn apply_effects(window: &Window, mode: &str) -> Result<(), String> {
    let config = effects_config(mode)?;
    window
        .set_effects(config)
        .map_err(|error| format!("应用材质 {} 失败: {}", mode, error))
}


fn apply_effects_to_webview(window: &WebviewWindow, mode: &str) -> Result<(), String> {
    let config = effects_config(mode)?;
    window
        .set_effects(config)
        .map_err(|error| format!("应用材质 {} 失败: {}", mode, error))
}


fn memory_mode(config: &Config) -> Option<String> {
    config
        .update_manager()
        .and_then(|um| um.get("windowTransparency"))
        .and_then(|node| node.get("mode"))
        .and_then(Value::as_str)
        .map(normalize_backdrop_mode)
}


pub fn disk_mode(store: &ConfigStore) -> Option<String> {
    let cfg = store.load();
    cfg.get("updateManager")
        .and_then(|um| um.get("windowTransparency"))
        .and_then(|node| node.get("mode"))
        .and_then(Value::as_str)
        .map(normalize_backdrop_mode)
}


pub fn startup_mode(store: &ConfigStore) -> String {
    disk_mode(store).unwrap_or_else(|| BACKDROP_DEFAULT.to_string())
}

fn persisted_mode(state: &AppState) -> String {
    if let Some(mode) = disk_mode(&state.config_store) {
        return mode;
    }
    let guard = state.config.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    memory_mode(&guard).unwrap_or_else(|| BACKDROP_DEFAULT.to_string())
}


fn persist_mode(store: &ConfigStore, config: &mut Config, mode: &str) -> Value {
    let um = config.update_manager_mut();
    let node = um
        .as_object_mut()
        .expect("update_manager_mut 保证对象")
        .entry("windowTransparency")
        .or_insert_with(|| json!({}));
    if !node.is_object() {
        *node = json!({});
    }
    node.as_object_mut()
        .expect("刚规范化为对象")
        .insert("mode".to_string(), json!(mode));

    let saved = store.save(&json!({"windowTransparency": {"mode": mode}}));
    if saved.get("ok").and_then(Value::as_bool) == Some(true) {
        crate::diagnostics::log(format!(
            "window:persist_mode:ok mode={} path={}",
            mode,
            store.path().display()
        ));
    } else {
        crate::diagnostics::log(format!(
            "window:persist_mode:failed mode={} errors={}",
            mode,
            saved.get("errors").map(Value::to_string).unwrap_or_default()
        ));
    }
    saved
}

fn write_persisted_mode(state: &AppState, mode: &str) {
    let mut guard = state
        .config
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _ = persist_mode(&state.config_store, &mut guard, mode);
}


fn transparency_response(mode: &str, applied: bool, supported: bool) -> Value {
    json!({
        "ok": true,
        "mode": mode,
        "supported": supported,
        "applied": applied,
        "windowTransparency": {"mode": mode},
        "dwm": {"mode": mode, "applied": applied}
    })
}


fn unsupported_response(mode: &str, reason: String) -> Value {
    json!({
        "ok": true,
        "mode": mode,
        "supported": false,
        "applied": false,
        "windowTransparency": {"mode": mode},
        "dwm": {"ok": false, "reason": reason},
        "errors": [reason]
    })
}

fn set_backdrop_impl(window: &Window, state: &AppState, raw_mode: &str) -> Value {
    let mode = normalize_backdrop_mode(raw_mode);
    match apply_effects(window, &mode) {
        Ok(()) => {
            write_persisted_mode(state, &mode);
            if let Ok(mut guard) = state.backdrop.write() {
                *guard = BackdropState {
                    mode: mode.clone(),
                    applied: true,
                    supported: true,
                };
            }
            let _ = state.bus.emit_window_transparency(WindowTransparencyPayload {
                mode: mode.clone(),
                applied: true,
                supported: true,
            });
            let _ = state.bus.emit_toast(ToastPayload {
                message: format!("已切换窗口材质：{}", backdrop_label(&mode)),
            });
            transparency_response(&mode, true, true)
        }
        Err(reason) => {


            let _ = apply_effects(window, "off");
            write_persisted_mode(state, "off");
            if let Ok(mut guard) = state.backdrop.write() {
                *guard = BackdropState {
                    mode: "off".to_string(),
                    applied: false,
                    supported: false,
                };
            }

            let _ = state.bus.emit_window_transparency(WindowTransparencyPayload {
                mode: "off".to_string(),
                applied: false,
                supported: false,
            });
            let _ = state.bus.emit_toast(ToastPayload {
                message: "系统不支持窗口材质，已保持实色背景".to_string(),
            });
            unsupported_response("off", reason)
        }
    }
}


fn resolved_mode(runtime: &BackdropState, persisted: &str) -> String {
    if runtime.applied {
        runtime.mode.clone()
    } else {
        persisted.to_string()
    }
}

fn get_backdrop_impl(state: &AppState) -> Value {
    let runtime = state
        .backdrop
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();


    let mode = resolved_mode(&runtime, &persisted_mode(state));
    transparency_response(&mode, runtime.applied, runtime.supported)
}


fn transition_backdrop(mode: &str, apply_result: Result<(), String>) -> (BackdropState, Value) {
    match apply_result {
        Ok(()) => (
            BackdropState {
                mode: mode.to_string(),
                applied: true,
                supported: true,
            },
            transparency_response(mode, true, true),
        ),
        Err(reason) => (
            BackdropState {
                mode: "off".to_string(),
                applied: false,
                supported: false,
            },
            unsupported_response("off", reason),
        ),
    }
}


pub fn startup_apply(state: &AppState) -> Value {
    let mode = startup_mode(&state.config_store);
    let runtime = state
        .backdrop
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();


    if runtime.applied && runtime.mode == mode {
        crate::diagnostics::log(format!(
            "window:startup_apply mode={} ok=true skipped=1",
            mode
        ));
        return transparency_response(&mode, true, true);
    }


    let window = match state.bus.app().get_webview_window("main") {
        Some(window) => window,
        None => {
            crate::diagnostics::log(format!(
                "window:startup_apply mode={} ok=false reason=no_window",
                mode
            ));
            return json!({
                "ok": false,
                "mode": mode,
                "supported": true,
                "applied": false,
                "errors": ["窗口尚未就绪，等待前端重试"]
            });
        }
    };

    let apply_result = apply_effects_to_webview(&window, &mode);
    let ok = apply_result.is_ok();
    if !ok {

        let _ = apply_effects_to_webview(&window, "off");
    }
    let (next, response) = transition_backdrop(&mode, apply_result);
    let next_mode = next.mode.clone();
    let next_applied = next.applied;
    let next_supported = next.supported;


    if next_mode != mode {
        write_persisted_mode(state, &next_mode);
    }
    let _ = state.bus.emit_window_transparency(WindowTransparencyPayload {
        mode: next_mode.clone(),
        applied: next_applied,
        supported: next_supported,
    });
    if let Ok(mut guard) = state.backdrop.write() {
        *guard = next;
    }

    crate::diagnostics::log(format!(
        "window:startup_apply mode={} ok={} applied={} supported={}",
        mode, ok, next_applied, next_supported
    ));
    response
}


#[tauri::command(rename = "setWindowBackdrop")]
pub fn set_window_backdrop(
    window: Window,
    state: State<'_, AppState>,
    mode: String,
) -> Value {
    set_backdrop_impl(&window, state.inner(), &mode)
}


#[tauri::command(rename = "setWindowTransparency")]
pub fn set_window_transparency(
    window: Window,
    state: State<'_, AppState>,
    mode: String,
) -> Value {
    set_backdrop_impl(&window, state.inner(), &mode)
}


#[tauri::command(rename = "getWindowBackdrop")]
pub fn get_window_backdrop(state: State<'_, AppState>) -> Value {
    get_backdrop_impl(state.inner())
}


#[tauri::command(rename = "getWindowTransparency")]
pub fn get_window_transparency(state: State<'_, AppState>) -> Value {
    get_backdrop_impl(state.inner())
}

fn maximize(window: &Window, state: &AppState) -> Value {
    match window.maximize() {
        Ok(()) => {
            let _ = state.bus.emit_window_state(WindowStatePayload {
                state: "maximized".to_string(),
                maximized: true,
            });
            json!({"ok": true, "maximized": true})
        }
        Err(error) => json!({"ok": false, "errors": [format!("最大化失败：{}", error)]}),
    }
}

fn restore(window: &Window, state: &AppState) -> Value {
    match window.unmaximize() {
        Ok(()) => {
            let _ = state.bus.emit_window_state(WindowStatePayload {
                state: "restored".to_string(),
                maximized: false,
            });
            json!({"ok": true, "maximized": false})
        }
        Err(error) => json!({"ok": false, "errors": [format!("还原失败：{}", error)]}),
    }
}

#[tauri::command(rename = "winMinimize")]
pub fn win_minimize(window: Window, state: State<'_, AppState>) -> Value {
    match window.minimize() {
        Ok(()) => {
            let _ = state.bus.emit_window_state(WindowStatePayload {
                state: "minimized".to_string(),
                maximized: window.is_maximized().unwrap_or(false),
            });
            json!({"ok": true})
        }
        Err(error) => json!({"ok": false, "errors": [format!("最小化失败：{}", error)]}),
    }
}

#[tauri::command(rename = "winMaximize")]
pub fn win_maximize(window: Window, state: State<'_, AppState>) -> Value {
    maximize(&window, state.inner())
}

#[tauri::command(rename = "winRestore")]
pub fn win_restore(window: Window, state: State<'_, AppState>) -> Value {
    restore(&window, state.inner())
}

#[tauri::command(rename = "winToggleMaximize")]
pub fn win_toggle_maximize(window: Window, state: State<'_, AppState>) -> Value {
    if window.is_maximized().unwrap_or(false) {
        restore(&window, state.inner())
    } else {
        maximize(&window, state.inner())
    }
}

#[tauri::command(rename = "winState")]
pub fn win_state(window: Window, _state: State<'_, AppState>) -> Value {
    let maximized = window.is_maximized().unwrap_or(false);
    let minimized = window.is_minimized().unwrap_or(false);
    json!({"ok": true, "maximized": maximized, "minimized": minimized})
}


#[tauri::command(rename = "onWindowState")]
pub fn on_window_state(
    state: String,
    maximized: bool,
    app_state: State<'_, AppState>,
) -> Value {
    let name = if state.trim().is_empty() {
        "restored".to_string()
    } else {
        state
    };
    let _ = app_state.bus.emit_window_state(WindowStatePayload {
        state: name,
        maximized,
    });
    json!({"ok": true})
}

#[tauri::command(rename = "hideToTray")]
pub fn hide_to_tray(window: WebviewWindow, _state: State<'_, AppState>) -> Value {
    let hide_result = window.hide();
    crate::tray::force_hide_window(&window);
    match hide_result {
        Ok(()) => {
            crate::diagnostics::log("tray:hide_to_tray ok".to_string());
            json!({"ok": true})
        }
        Err(error) => {
            crate::diagnostics::log(format!("tray:hide_to_tray failed: {}", error));
            json!({"ok": false, "errors": [format!("最小化到托盘失败：{}", error)]})
        }
    }
}

#[tauri::command(rename = "forceClose")]
pub fn force_close(app: AppHandle, state: State<'_, AppState>) -> Value {
    state.close_guard.allow_force_exit();
    crate::diagnostics::log("app:force_close".to_string());
    app.exit(0);
    json!({"ok": true})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::RwLock;

    #[test]
    fn normalize_matches_python_backdrop_modes() {
        assert_eq!(normalize_backdrop_mode("mica"), "mica");
        assert_eq!(normalize_backdrop_mode("ACRYLIC"), "acrylic");
        assert_eq!(normalize_backdrop_mode("  off  "), "off");
        assert_eq!(normalize_backdrop_mode(""), BACKDROP_DEFAULT);
        assert_eq!(normalize_backdrop_mode("legacy"), BACKDROP_DEFAULT);
    }

    #[test]
    fn supported_modes_are_verbatim() {
        assert_eq!(BACKDROP_MODES, ["mica", "acrylic", "off"]);
        assert_eq!(BACKDROP_DEFAULT, "mica");
    }

    #[test]
    fn transparency_response_shape_matches_python() {
        let value = transparency_response("acrylic", true, true);
        assert_eq!(value["ok"], true);
        assert_eq!(value["mode"], "acrylic");
        assert_eq!(value["applied"], true);
        assert_eq!(value["supported"], true);
        assert_eq!(value["windowTransparency"]["mode"], "acrylic");
        assert_eq!(value["dwm"]["mode"], "acrylic");
    }

    #[test]
    fn backdrop_state_default_is_mica_unapplied_but_supported() {
        assert_eq!(
            BackdropState::default(),
            BackdropState {
                mode: "mica".to_string(),
                applied: false,
                supported: true,
            }
        );
    }

    #[test]
    fn labels_match_python_strings() {
        assert_eq!(backdrop_label("mica"), "Mica（壁纸模糊）");
        assert_eq!(backdrop_label("acrylic"), "亚克力（壁纸与后窗模糊）");
        assert_eq!(backdrop_label("off"), "实色（关闭窗口材质）");
    }

    #[test]
    fn state_guard_is_only_read_for_lock_availability() {

        let lock = RwLock::new(BackdropState::default());
        assert!(lock.read().is_ok());
    }


    #[test]
    fn p07_restart_resolves_persisted_mode() {
        let restarted = BackdropState {
            mode: BACKDROP_DEFAULT.to_string(),
            applied: false,
            supported: true,
        };
        assert_eq!(resolved_mode(&restarted, "acrylic"), "acrylic");
        assert_eq!(resolved_mode(&restarted, "off"), "off");
        let applied = BackdropState {
            mode: "mica".to_string(),
            applied: true,
            supported: true,
        };
        assert_eq!(resolved_mode(&applied, "off"), "mica");
    }


    #[test]
    fn p08_startup_apply_success_marks_applied_from_disk_mode() {
        let dir = std::env::temp_dir().join(format!("h3-backdrop-p08-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("可创建临时目录");
        let path = dir.join("ncnn vulkan CC-config.json");
        let _ = fs::remove_file(&path);

        let store = ConfigStore::new(&path);
        let mut config = Config::default();
        let _ = persist_mode(&store, &mut config, "acrylic");


        let restarted_store = ConfigStore::new(&path);
        let disk = disk_mode(&restarted_store).expect("重启后必须读到 acrylic");
        assert_eq!(disk, "acrylic");

        let (next, response) = transition_backdrop(&disk, Ok(()));
        assert_eq!(next.mode, "acrylic");
        assert!(next.applied, "启动施加成功后必须置 applied=true");
        assert!(next.supported);
        assert_eq!(response["mode"], "acrylic");
        assert_eq!(response["applied"], true);
        assert_eq!(response["supported"], true);
        let _ = fs::remove_dir_all(&dir);
    }


    #[test]
    fn p08_startup_apply_unsupported_falls_back_to_off() {
        let (next, response) = transition_backdrop("acrylic", Err("DWM 不支持".to_string()));
        assert_eq!(next.mode, "off");
        assert!(!next.applied);
        assert!(!next.supported, "不支持必须显式 supported=false");
        assert_eq!(response["mode"], "off");
        assert_eq!(response["applied"], false);
        assert_eq!(response["supported"], false);
    }


    #[test]
    fn p08_pending_state_is_not_unsupported() {
        let pending = BackdropState {
            mode: "acrylic".to_string(),
            applied: false,
            supported: true,
        };
        let response = transparency_response(&pending.mode, pending.applied, pending.supported);
        assert_eq!(response["mode"], "acrylic");
        assert_eq!(response["applied"], false);
        assert_eq!(response["supported"], true);
    }


    #[test]
    fn p07_persist_mode_survives_configstore_restart() {
        let dir = std::env::temp_dir().join(format!("h3-backdrop-p07-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("可创建临时目录");
        let path = dir.join("ncnn vulkan CC-config.json");
        let _ = fs::remove_file(&path);

        let store = ConfigStore::new(&path);
        let mut config = Config::default();
        for mode in BACKDROP_MODES {
            let saved = persist_mode(&store, &mut config, mode);
            assert_eq!(saved.get("ok").and_then(Value::as_bool), Some(true), "{} 必须写盘成功", mode);

            let text = fs::read_to_string(&path).expect("配置文件必须存在");
            let on_disk: Value = serde_json::from_str(&text).expect("配置必须是合法 JSON");
            assert_eq!(
                on_disk["updateManager"]["windowTransparency"]["mode"],
                json!(mode),
                "{} 必须落盘到 updateManager.windowTransparency.mode", mode
            );
            assert_eq!(memory_mode(&config).as_deref(), Some(mode));


            let restarted = ConfigStore::new(&path);
            assert_eq!(disk_mode(&restarted).as_deref(), Some(mode), "重启后必须恢复 {}", mode);
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
