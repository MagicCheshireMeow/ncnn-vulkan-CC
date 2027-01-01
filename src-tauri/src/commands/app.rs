

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::State;

use crate::config::store::ConfigStore;
use crate::engine::{engine_key, Engine};
use crate::AppState;


#[tauri::command(rename = "saveConfig")]
pub fn save_config(cfg: Value, state: State<'_, AppState>) -> Value {
    let path = state.config_store.path().to_path_buf();
    let mut root = match std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(Value::is_object)
    {
        Some(value) => value,
        None => json!({}),
    };
    let Some(source) = cfg.as_object() else {
        return json!({"ok": false, "errors": ["保存配置失败：配置必须是对象"]});
    };
    if let Some(target) = root.as_object_mut() {
        for (key, value) in source {
            if key == "updateManager" {
                continue;
            }
            target.insert(key.clone(), value.clone());
        }
    }
    let text = match serde_json::to_string_pretty(&root) {
        Ok(text) => text,
        Err(err) => return json!({"ok": false, "errors": [format!("保存配置失败：{}", err)]}),
    };
    let mut temp = path.as_os_str().to_os_string();
    temp.push(crate::constants::CONFIG_TMP_SUFFIX);
    let temp_path = PathBuf::from(temp);
    if let Err(err) = std::fs::write(&temp_path, text.as_bytes()) {
        return json!({"ok": false, "errors": [format!("保存配置失败：{}", err)]});
    }
    if let Err(err) = crate::config::store::atomic_replace(&temp_path, &path) {
        let _ = std::fs::remove_file(&temp_path);
        return json!({"ok": false, "errors": [format!("保存配置失败：{}", err)]});
    }
    state.config_store.invalidate();
    json!({"ok": true, "path": path.to_string_lossy().into_owned()})
}


#[tauri::command(rename = "loadConfig")]
pub fn load_config(state: State<'_, AppState>) -> Value {
    let path = state.config_store.path().to_path_buf();
    if !path.is_file() {
        return json!({"ok": false, "errors": [format!("未找到配置文件：{}", path.display())]});
    }
    match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(value) if value.is_object() => json!({
                "ok": true,
                "config": value,
                "path": path.to_string_lossy().into_owned(),
            }),
            Ok(_) => json!({"ok": false, "errors": ["读取配置失败：配置文件格式不正确"]}),
            Err(err) => json!({"ok": false, "errors": [format!("读取配置失败：{}", err)]}),
        },
        Err(err) => json!({"ok": false, "errors": [format!("读取配置失败：{}", err)]}),
    }
}


#[derive(Debug, Clone)]
pub struct CliOverride {

    pub exe: PathBuf,

    pub dir: PathBuf,
}


#[derive(Debug, Clone)]
pub struct ResolvedCli {

    pub engine: Engine,

    pub key: &'static str,

    pub exe: String,


    pub dir: PathBuf,


    pub cwd: PathBuf,

    pub cli_dir: String,
}


fn json_str(value: Value) -> String {
    value.as_str().unwrap_or("").trim().to_string()
}


pub fn configured_cli_dir(store: &ConfigStore, key: &str) -> String {
    if key == "video" {
        let legacy = json_str(store.get("program.cliDir", json!("")));
        if !legacy.is_empty() {
            return legacy;
        }
        json_str(store.get("engines.video.cliDir", json!("")))
    } else {
        json_str(store.get(&format!("engines.{}.cliDir", key), json!("")))
    }
}


pub fn resolve_cli_with(
    store: &ConfigStore,
    key: &str,
    overrides: Option<&HashMap<String, CliOverride>>,
) -> ResolvedCli {
    let engine = Engine::from_key(key);
    let key = engine.key();
    let exe_name = engine.spec().exe;
    let configured = configured_cli_dir(store, key);


    let manual = overrides
        .and_then(|map| map.get(key))
        .filter(|entry| entry.exe.is_file());
    let (manual_exe, chosen_dir) = if let Some(entry) = manual {
        (
            Some(entry.exe.clone()),
            Some(entry.dir.to_string_lossy().into_owned()),
        )
    } else if !configured.is_empty() && Path::new(&configured).join(exe_name).is_file() {
        (None, Some(configured.clone()))
    } else {
        (None, None)
    };


    let exe = match manual_exe {
        Some(path) => path.to_string_lossy().into_owned(),
        None => crate::commands::build::resolve_exe(engine, chosen_dir.as_deref()),
    };
    let exe_path = PathBuf::from(&exe);


    let dir = exe_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(crate::constants::app_dir);


    let cwd = crate::constants::app_dir();
    ResolvedCli {
        engine,
        key,
        exe,
        dir,
        cwd,
        cli_dir: chosen_dir.unwrap_or(configured),
    }
}


pub(crate) fn resolve_cli_state(state: &AppState, key: &str) -> ResolvedCli {
    let overrides = state.cli_override.read().ok();
    resolve_cli_with(&state.config_store, key, overrides.as_deref())
}


fn resolve_exe_and_cwd(state: &AppState, key: &str) -> (String, PathBuf) {
    let resolved = resolve_cli_state(state, key);
    (resolved.exe, resolved.cwd)
}


fn log_cli(stage: &str, key: &str, cli_dir: &str, exe: &str, cwd: &Path) {
    crate::diagnostics::log(format!(
        "{}: engine={} cli_dir={} exe={} cwd={}",
        stage,
        key,
        cli_dir,
        exe,
        cwd.display()
    ));
}


fn log_resolution(stage: &str, resolved: &ResolvedCli) {
    log_cli(
        stage,
        resolved.key,
        &resolved.cli_dir,
        &resolved.exe,
        &resolved.cwd,
    );
}


fn cli_info_json(state: &AppState, key: &str) -> Value {
    let resolved = resolve_cli_state(state, key);
    log_resolution("getCliInfo", &resolved);
    let spec = resolved.engine.spec();
    json!({
        "ok": true,
        "engine": resolved.key,
        "exe": resolved.exe,
        "path": resolved.exe,
        "dir": resolved.dir.to_string_lossy().into_owned(),
        "cliDir": resolved.cli_dir,
        "cwd": resolved.cwd.to_string_lossy().into_owned(),
        "zip": spec.zip,
        "specDir": spec.dir,
        "exists": Path::new(&resolved.exe).is_file(),
        "configPath": crate::constants::config_path().to_string_lossy().into_owned(),
    })
}


#[tauri::command(rename = "getCliInfo")]
pub fn get_cli_info(engine: String, state: State<'_, AppState>) -> Value {
    cli_info_json(state.inner(), engine_key(&engine))
}


fn engine_from_exe(path: &Path) -> Engine {
    crate::engine::engine_from_exe(path)
}


#[tauri::command(rename = "pickCli")]
pub fn pick_cli(path: String, state: State<'_, AppState>) -> Value {
    let candidate = PathBuf::from(path.trim());
    let engine = engine_from_exe(&candidate);
    let dir = candidate
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(crate::constants::app_dir);
    let checked = crate::commands::fs::validate_cli(
        &candidate.to_string_lossy(),
        engine,
        &dir.to_string_lossy(),
    );
    if checked.get("ok").and_then(Value::as_bool) != Some(true) {
        return checked;
    }
    if let Ok(mut map) = state.cli_override.write() {
        map.insert(
            engine.key().to_string(),
            CliOverride {
                exe: candidate,
                dir,
            },
        );
    }
    cli_info_json(state.inner(), engine.key())
}


#[tauri::command(rename = "showHelp")]
pub fn show_help(engine: Option<String>, state: State<'_, AppState>) -> Value {
    let key = engine_key(engine.as_deref().unwrap_or("video"));
    let (exe, cwd) = resolve_exe_and_cwd(state.inner(), key);
    log_cli(
        "showHelp",
        key,
        &configured_cli_dir(&state.config_store, key),
        &exe,
        &cwd,
    );
    crate::process::manager::ProcessManager::show_help(Path::new(&exe), &cwd)
}


fn probe_vulkan_cached(state: &AppState, key: &str) -> Value {
    if let Some(probe) = crate::vulkan::cache_get(key) {
        let mut value = probe.to_value();
        value["ok"] = json!(true);
        value["engine"] = json!(key);
        value["cached"] = json!(true);
        return value;
    }
    let resolved = resolve_cli_state(state, key);
    let started = std::time::Instant::now();
    match crate::vulkan::probe(
        Path::new(&resolved.exe),
        &resolved.cwd,
        Duration::from_secs(5),
    ) {
        Ok(text) => {
            let probe = crate::vulkan::parse_devices(&text);
            if probe.devices.is_empty() {
                let reason = "CLI -h 输出未解析到 Vulkan 设备行".to_string();
                crate::diagnostics::log(format!(
                    "ui:vulkan:probe engine={} ok=false reason={} elapsed_ms={}",
                    key,
                    reason,
                    started.elapsed().as_millis()
                ));
                return json!({"ok": false, "engine": key, "error": reason, "devices": [], "cpuAvailable": false});
            }
            let mut value = probe.to_value();
            value["ok"] = json!(true);
            value["engine"] = json!(key);
            value["cached"] = json!(false);
            crate::diagnostics::log(format!(
                "ui:vulkan:probe engine={} ok=true devices={} cpuAvailable={} elapsed_ms={}",
                key,
                probe.devices.len(),
                probe.cpu_available,
                started.elapsed().as_millis()
            ));
            crate::vulkan::cache_put(key, probe);
            value
        }
        Err(reason) => {
            crate::diagnostics::log(format!(
                "ui:vulkan:probe engine={} ok=false reason={} elapsed_ms={}",
                key,
                reason,
                started.elapsed().as_millis()
            ));
            json!({"ok": false, "engine": key, "error": reason, "devices": [], "cpuAvailable": false})
        }
    }
}


#[tauri::command(rename = "listVulkanDevices")]
pub fn list_vulkan_devices(engine: String, state: State<'_, AppState>) -> Value {
    probe_vulkan_cached(state.inner(), engine_key(&engine))
}


#[tauri::command(rename = "listNativeVulkanDevices")]
pub fn list_native_vulkan_devices() -> Value {
    crate::vulkan_native::list_native_devices()
}


pub(crate) fn run_cfg(state: &AppState, cfg: &Value) -> Value {
    let engine = cfg.get("engine").and_then(Value::as_str).unwrap_or("video");
    let key = engine_key(engine);
    let (exe, cwd) = resolve_exe_and_cwd(state, key);
    log_cli(
        "runCommand",
        key,
        &configured_cli_dir(&state.config_store, key),
        &exe,
        &cwd,
    );
    let e = Engine::from_key(key);
    let built = crate::commands::build::build_command(e, cfg, &exe);
    if !built.errors.is_empty() {
        return json!({"ok": false, "errors": built.errors});
    }

    state.close_guard.set_process_busy(true);
    let result = state.process.run(
        &built.args,
        &cwd,
        &built.preview,
        built.warnings.clone(),
    );
    if result.get("ok").and_then(Value::as_bool) != Some(true) {

        state.close_guard.set_process_busy(false);
    }
    result
}


#[tauri::command(rename = "runCommand")]
pub fn run_command(cfg: Value, state: State<'_, AppState>) -> Value {
    run_cfg(state.inner(), &cfg)
}


#[tauri::command(rename = "stopProcess")]
pub fn stop_process(state: State<'_, AppState>) -> Value {
    let result = state.process.stop();
    if result.get("ok").and_then(Value::as_bool) == Some(true) {
        state.close_guard.set_process_busy(false);
    }
    result
}


#[tauri::command(rename = "pollLogs")]
pub fn poll_logs(state: State<'_, AppState>) -> Value {
    if let Ok(mut heartbeat) = state.ui_heartbeat.lock() {
        *heartbeat = std::time::Instant::now();
    }
    let mut result = state.process.poll_logs();

    if result.get("running").and_then(Value::as_bool) == Some(false)
        && state.close_guard.is_busy()
    {
        state.close_guard.set_process_busy(false);
    }
    if let Some(object) = result.as_object_mut() {
        let controller = if state
            .queue_driver_active
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            "backend"
        } else {
            "frontend"
        };
        object.insert("queueController".to_string(), json!(controller));
        let active = match state.queue.running_info() {
            Some((id, engine)) => json!({"id": id, "engine": engine}),
            None => Value::Null,
        };
        object.insert("queueActive".to_string(), active);
        let outcome = state
            .queue_last_result
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
            .unwrap_or(Value::Null);
        object.insert("queueOutcome".to_string(), outcome);
        object.insert(
            "trayAvailable".to_string(),
            json!(state.tray_available.load(std::sync::atomic::Ordering::SeqCst)),
        );
    }
    result
}


#[tauri::command(rename = "getUpdateState")]
pub fn get_update_state(state: State<'_, AppState>) -> Value {

    let cfg = state.config_store.load();
    let um = cfg.get("updateManager").cloned().unwrap_or(json!({}));

    let prompts = crate::update::runtime::RuntimeChecker::all_prompts(&um);
    let tasks = state.downloader.snapshots();


    let free_bytes = crate::util::path::free_space_cached(&crate::constants::app_dir());
    let mut free_by_engine = serde_json::Map::new();
    for engine in crate::engine::ENGINE_ORDER {
        let root = crate::download::models_task::engine_model_root_under(
            &crate::constants::app_dir(),
            &um,
            engine,
        );
        free_by_engine.insert(
            engine.key().to_string(),
            json!(crate::util::path::free_space_cached(&root)),
        );
    }
    let video_models = crate::update::runtime::RuntimeChecker::persisted_state(&um, "video")
        .get("models")
        .cloned()
        .unwrap_or(json!({}));
    let estimate = video_models
        .get("estimate")
        .and_then(Value::as_u64)
        .unwrap_or_else(|| {
            let sizes = video_models.get("groupSizes").cloned().unwrap_or(json!({}));
            video_models
                .get("selectedGroups")
                .and_then(Value::as_array)
                .map(|groups| {
                    groups
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|g| sizes.get(g).and_then(Value::as_u64).unwrap_or(0))
                        .sum()
                })
                .unwrap_or(0)
        });
    json!({
        "ok": true,
        "version": crate::VERSION,
        "updateManager": um,
        "prompts": prompts,
        "tasks": tasks,
        "freeBytes": free_bytes,
        "freeBytesByEngine": Value::Object(free_by_engine),
        "estimateBytes": estimate,
        "estimateLabel": crate::update::checker::human_bytes(estimate),
    })
}


#[tauri::command(rename = "pollUpdateEvents")]
pub fn poll_update_events(state: State<'_, AppState>) -> Value {
    const LIMIT: usize = crate::events::POLL_QUEUE_CAPACITY;
    let events = state.bus.drain_events(LIMIT);
    let pending = state.bus.queued_events();
    json!({"ok": true, "events": events, "pending": pending})
}


#[tauri::command(rename = "requestClose")]
pub fn request_close(app: tauri::AppHandle, state: State<'_, AppState>) -> Value {
    state.close_guard.expire_stale();
    let token = uuid::Uuid::new_v4().to_string();
    state.close_guard.begin_confirm(token.clone());
    crate::tray::show_main_window(&app);
    let _ = state.bus.emit_ui_command(crate::events::UiCommandPayload {
        cmd: crate::events::UiCommand::CloseConfirm,
        token,
        tray_available: Some(state.tray_available.load(std::sync::atomic::Ordering::SeqCst)),
    });
    json!({"ok": true, "deferred": true})
}


#[tauri::command(rename = "uiLog")]
pub fn ui_log(message: String, _state: State<'_, AppState>) -> Value {
    crate::diagnostics::log(format!("ui:{}", message));
    json!({"ok": true})
}


pub const COMMAND_NAMES: &[&str] = &[
    "saveConfig", "loadConfig", "getCliInfo", "pickCli", "showHelp",
    "listVulkanDevices", "listNativeVulkanDevices", "runCommand", "stopProcess", "pollLogs", "getUpdateState",
    "pollUpdateEvents", "requestClose",

    "queueEnqueue", "queueList", "queuePause", "queueResume", "queueStopTask",
    "queueDelete", "queueMove", "queueReorder", "queueNext", "queueFinish",
    "queueClearFinished",
];


#[tauri::command(rename = "bind_window")]
pub fn bind_window(_state: State<'_, AppState>) -> Value {
    json!({"ok": true})
}


#[tauri::command(rename = "applyStartupTransparency")]
pub fn apply_startup_transparency(state: State<'_, AppState>) -> Value {
    crate::commands::window::startup_apply(state.inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;


    fn temp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "h3-cli-resolution-{}-{}",
            std::process::id(),
            tag
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("可创建临时根目录");
        root
    }


    fn version_folder(root: &Path, engine: Engine, tag: &str) -> PathBuf {
        let folder = root.join(engine.dir_name(tag));
        fs::create_dir_all(&folder).expect("可创建版本文件夹");
        fs::write(folder.join(engine.spec().exe), b"MZ").expect("可写模拟 exe");
        folder
    }


    fn store_with(root: &Path, um: Value) -> ConfigStore {
        let path = root.join(crate::constants::CONFIG_FILE);
        fs::write(&path, json!({"updateManager": um}).to_string()).expect("可写配置");
        ConfigStore::new(path)
    }

    fn assert_resolved(resolved: &ResolvedCli, folder: &Path, engine: Engine) {
        let expected_exe = folder.join(engine.spec().exe).to_string_lossy().into_owned();

        assert_eq!(resolved.exe, expected_exe, "exe 必须落在版本文件夹");
        assert_eq!(resolved.dir, folder, "dir 必须等于版本文件夹（exe 所在目录）");

        assert_eq!(
            resolved.cwd,
            crate::constants::app_dir(),
            "cwd 必须等于 app 根目录（3.2.2 回归：曾错用 exe 父目录）"
        );
        assert!(Path::new(&resolved.exe).is_file(), "模拟 exe 必须存在");
        assert_eq!(resolved.key, engine.key());
    }


    #[test]
    fn cli_dir_image_resolves_to_version_folder_and_cwd() {
        let root = temp_root("image");
        let folder = version_folder(&root, Engine::Image, "20261118");
        let store = store_with(
            &root,
            json!({"engines": {"image": {"version": "20261118", "cliDir": folder.to_string_lossy()}}}),
        );
        let resolved = resolve_cli_with(&store, "image", None);
        assert_resolved(&resolved, &folder, Engine::Image);
        let _ = fs::remove_dir_all(&root);
    }


    #[test]
    fn cli_dir_video_legacy_program_dir_resolves() {
        let root = temp_root("video-legacy");
        let folder = version_folder(&root, Engine::Video, "20261205");
        let store = store_with(
            &root,
            json!({"program": {"version": "20261205", "cliDir": folder.to_string_lossy()}}),
        );
        let resolved = resolve_cli_with(&store, "video", None);
        assert_resolved(&resolved, &folder, Engine::Video);

        assert_eq!(configured_cli_dir(&store, "video"), folder.to_string_lossy());
        let _ = fs::remove_dir_all(&root);
    }


    #[test]
    fn cli_dir_video_engines_dir_compatible() {
        let root = temp_root("video-engines");
        let folder = version_folder(&root, Engine::Video, "20261127");
        let store = store_with(
            &root,
            json!({"engines": {"video": {"version": "20261127", "cliDir": folder.to_string_lossy()}}}),
        );
        let resolved = resolve_cli_with(&store, "video", None);
        assert_resolved(&resolved, &folder, Engine::Video);
        let _ = fs::remove_dir_all(&root);
    }


    #[test]
    fn cli_dir_invalid_falls_back_to_app_dir_for_all_engines() {
        let root = temp_root("fallback");
        let missing = root.join("definitely-not-installed").join("nested");
        let store = store_with(
            &root,
            json!({
                "program": {"cliDir": missing.to_string_lossy()},
                "engines": {
                    "video": {"cliDir": missing.to_string_lossy()},
                    "image": {"cliDir": missing.to_string_lossy()},
                }
            }),
        );
        for engine in crate::engine::ENGINE_ORDER {
            let resolved = resolve_cli_with(&store, engine.key(), None);
            let expected = crate::constants::app_dir().join(engine.spec().exe);
            assert_eq!(resolved.exe, expected.to_string_lossy(), "{} 回退 exe", engine.key());
            assert_eq!(resolved.dir, crate::constants::app_dir(), "{} 回退 dir", engine.key());
            assert_eq!(
                resolved.cwd,
                crate::constants::app_dir(),
                "{} 回退 cwd 仍是 app 根目录",
                engine.key()
            );
        }
        let _ = fs::remove_dir_all(&root);
    }


    #[test]
    fn cli_dir_without_exe_falls_back_to_app_dir() {
        let root = temp_root("no-exe");
        let folder = root.join("h3image-ncnn-vulkan-20261118-windows");
        fs::create_dir_all(&folder).expect("可创建空版本文件夹");
        let store = store_with(
            &root,
            json!({"engines": {"image": {"cliDir": folder.to_string_lossy()}}}),
        );
        let resolved = resolve_cli_with(&store, "image", None);
        assert_eq!(
            resolved.exe,
            crate::constants::app_dir()
                .join(Engine::Image.spec().exe)
                .to_string_lossy()
        );
        assert_eq!(resolved.cwd, crate::constants::app_dir(), "回退 cwd 仍是 app 根目录");
        let _ = fs::remove_dir_all(&root);
    }


    #[test]
    fn cli_info_path_matches_resolved_exe() {
        let root = temp_root("cli-info");
        let folder = version_folder(&root, Engine::Image, "20261118");
        let store = store_with(
            &root,
            json!({"engines": {"image": {"cliDir": folder.to_string_lossy()}}}),
        );
        let resolved = resolve_cli_with(&store, "image", None);
        let spec = resolved.engine.spec();
        let info = json!({
            "ok": true,
            "engine": resolved.key,
            "exe": resolved.exe,
            "path": resolved.exe,
            "dir": resolved.dir.to_string_lossy().into_owned(),
            "cwd": resolved.cwd.to_string_lossy().into_owned(),
            "zip": spec.zip,
            "exists": Path::new(&resolved.exe).is_file(),
        });
        assert_eq!(info["path"], resolved.exe);
        assert_eq!(info["exe"], resolved.exe);
        assert_eq!(info["dir"].as_str(), Some(resolved.dir.to_string_lossy().as_ref()));
        assert_eq!(
            info["cwd"].as_str(),
            Some(crate::constants::app_dir().to_string_lossy().as_ref()),
            "getCliInfo.cwd 必须是 app 根目录"
        );
        assert_eq!(info["exists"], true);
        let _ = fs::remove_dir_all(&root);
    }


    #[test]
    fn manual_cli_override_wins_over_config() {
        let root = temp_root("override");
        let configured = version_folder(&root, Engine::Image, "20261118");
        let manual_dir = root.join("manual-pick");
        fs::create_dir_all(&manual_dir).expect("可创建手动目录");
        let manual_exe = manual_dir.join(Engine::Image.spec().exe);
        fs::write(&manual_exe, b"MZ").expect("可写手动 exe");
        let store = store_with(
            &root,
            json!({"engines": {"image": {"cliDir": configured.to_string_lossy()}}}),
        );
        let mut overrides = HashMap::new();
        overrides.insert(
            "image".to_string(),
            CliOverride {
                exe: manual_exe.clone(),
                dir: manual_dir.clone(),
            },
        );
        let resolved = resolve_cli_with(&store, "image", Some(&overrides));
        assert_resolved(&resolved, &manual_dir, Engine::Image);
        assert_eq!(resolved.exe, manual_exe.to_string_lossy());
        assert_eq!(resolved.cwd, crate::constants::app_dir(), "手动覆盖也不改 cwd 语义");
        let _ = fs::remove_dir_all(&root);
    }


    #[test]
    #[cfg(windows)]
    fn real_machine_user_config_resolves_to_version_folder() {
        let config = PathBuf::from(r"C:\ProtableApp\ncnn vulkan CC\ncnn vulkan CC-config.json");
        if !config.is_file() {
            return;
        }
        let store = ConfigStore::new(&config);
        let mut checked = 0usize;
        for engine in crate::engine::ENGINE_ORDER {
            let cli_dir = configured_cli_dir(&store, engine.key());
            if cli_dir.is_empty() {
                continue;
            }
            let expected = Path::new(&cli_dir).join(engine.spec().exe);
            if !expected.is_file() {
                continue;
            }
            let resolved = resolve_cli_with(&store, engine.key(), None);
            assert_eq!(
                resolved.exe,
                expected.to_string_lossy(),
                "{} 必须解析到版本文件夹的真实 exe",
                engine.key()
            );
            assert_eq!(
                resolved.dir,
                PathBuf::from(&cli_dir),
                "{} 的 dir（CLI 所在目录）必须是版本文件夹",
                engine.key()
            );
            assert_eq!(
                resolved.cwd,
                crate::constants::app_dir(),
                "{} 的 cwd 必须是 app 根目录（3.2.3 回归修复）",
                engine.key()
            );
            checked += 1;
        }
        assert!(checked > 0, "至少应验证到一个已安装引擎");
    }


    #[test]
    #[cfg(windows)]
    fn real_machine_resolved_exe_launches_help_with_resolved_cwd() {
        let config = PathBuf::from(r"C:\ProtableApp\ncnn vulkan CC\ncnn vulkan CC-config.json");
        if !config.is_file() {
            return;
        }
        let store = ConfigStore::new(&config);
        let resolved = resolve_cli_with(&store, "image", None);
        if !Path::new(&resolved.exe).is_file() {
            return;
        }
        let manager = crate::process::ProcessManager::default();
        let args = vec![resolved.exe.clone(), "-h".to_string()];
        let started = manager.run(&args, &resolved.cwd, "real-cli -h", vec![]);
        assert_eq!(started["ok"], true, "真实 CLI 启动失败: {:?}", started);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let mut collected: Vec<String> = Vec::new();
        loop {
            let poll = manager.poll_logs();
            for line in poll["lines"].as_array().into_iter().flatten() {
                if let Some(text) = line[1].as_str() {
                    collected.push(text.to_string());
                }
            }
            if poll["running"].as_bool() == Some(false) && !poll["result"].is_null() {
                assert_eq!(poll["result"]["code"], 0, "真实 CLI -h 退出码非 0");
                break;
            }
            assert!(std::time::Instant::now() < deadline, "真实 CLI -h 超过 30 秒");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let text = collected.join("\n");
        assert!(text.contains("Usage: h3image-ncnn-vulkan"), "真实 help 输出异常: {}", text);
    }


    #[test]
    #[cfg(windows)]
    #[ignore = "需要真实用户安装目录 + Vulkan GPU + 大模型，手动用 --ignored 执行"]
    fn real_machine_generation_with_app_root_cwd() {
        let config = PathBuf::from(r"C:\ProtableApp\ncnn vulkan CC\ncnn vulkan CC-config.json");
        if !config.is_file() {
            return;
        }
        let store = ConfigStore::new(&config);
        let resolved = resolve_cli_with(&store, "image", None);
        if !Path::new(&resolved.exe).is_file() {
            return;
        }
        assert_eq!(
            resolved.cwd,
            crate::constants::app_dir(),
            "解析出的 cwd 必须是 app 根目录"
        );
        assert!(
            resolved.dir != resolved.cwd,
            "v3 布局下 exe 目录与 cwd 必须解耦（exe 在版本文件夹，cwd 在 app 根目录）"
        );


        let real_app_root = config
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(crate::constants::app_dir);

        let out = std::env::temp_dir().join(format!(
            "h3-v323-cwd-{}-{}.png",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        ));
        let _ = fs::remove_file(&out);
        let args = vec![
            resolved.exe.clone(),
            "-p".to_string(),
            "一只超写实的三花猫".to_string(),
            "-o".to_string(),
            out.to_string_lossy().into_owned(),
            "-s".to_string(),
            "256,256".to_string(),
            "-m".to_string(),
            "models/h3image".to_string(),
            "-g".to_string(),
            "0".to_string(),
            "-l".to_string(),
            "1".to_string(),
            "-b".to_string(),
            "1".to_string(),
        ];
        let manager = crate::process::ProcessManager::default();
        let started = manager.run(
            &args,
            &real_app_root,
            "real-image-gen -s 256,256 -l 1 -b 1",
            vec![],
        );
        assert_eq!(started["ok"], true, "真实生成启动失败: {:?}", started);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(900);
        let mut collected: Vec<String> = Vec::new();
        let final_code = loop {
            let poll = manager.poll_logs();
            for line in poll["lines"].as_array().into_iter().flatten() {
                if let Some(text) = line[1].as_str() {
                    collected.push(text.to_string());
                }
            }
            if poll["running"].as_bool() == Some(false) && !poll["result"].is_null() {
                break poll["result"]["code"].as_i64();
            }
            assert!(std::time::Instant::now() < deadline, "真实生成超过 900 秒");
            std::thread::sleep(std::time::Duration::from_millis(200));
        };
        let text = collected.join("\n");
        assert!(
            !text.contains("missing model file"),
            "3.2.3 不应再报 missing model file，实际日志: {}",
            text
        );
        assert_eq!(final_code, Some(0), "真实生成退出码异常，日志: {}", text);
        assert!(out.is_file(), "真实生成应产出 png: {}", out.display());
        let _ = fs::remove_file(&out);
    }


    #[test]
    fn engine_from_exe_file_name() {
        assert_eq!(engine_from_exe(Path::new(r"C:\x\h3-ncnn-vulkan.exe")), Engine::Video);
        assert_eq!(engine_from_exe(Path::new(r"C:\x\h3image-ncnn-vulkan.exe")), Engine::Image);
        assert_eq!(engine_from_exe(Path::new(r"C:\x\magi2-ncnn-vulkan.exe")), Engine::Video);
        assert_eq!(engine_from_exe(Path::new(r"C:\x\unknown.exe")), Engine::Video);
    }
}
