

use std::path::Path;

use serde_json::{json, Map, Value};
use tauri::State;

use crate::config::store::ConfigStore;
use crate::engine::{engine_key, Engine};
use crate::AppState;


fn store(state: &AppState) -> &ConfigStore {
    &state.config_store
}

fn um(state: &AppState) -> Value {
    store(state).load().get("updateManager").cloned().unwrap_or(json!({}))
}

fn patch_um(state: &AppState, section: &str, key: &str, value: &Value) -> Value {
    if key.is_empty() {

        store(state).patch("updateManager", section, value)
    } else {

        store(state).patch(section, key, value)
    }
}

fn engine_of(s: &str) -> Engine {
    match engine_key(s) {
        "image" => Engine::Image,
        _ => Engine::Video,
    }
}


const VALID_SOURCES: [&str; 2] = ["modelscope", "huggingface"];

const WORKFLOW_ORDER: [&str; 3] = ["t2va", "fl2va", "ref2va"];

const KEEP_OLD_POLICIES: [&str; 3] = ["all", "one", "none"];


fn now_ts() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}


fn open_external_url(url: &str) -> Result<(), String> {
    let text = url.trim();
    if text.is_empty() {
        return Err("链接为空".to_string());
    }
    let lower = text.to_ascii_lowercase();
    if !lower.starts_with("https://") && !lower.starts_with("http://") {
        return Err("仅支持打开 http/https 链接".to_string());
    }
    tauri_plugin_opener::open_url(text, None::<&str>).map_err(|e| e.to_string())
}


fn prompt_base_section(base_kind: &str) -> &'static str {
    if base_kind == "program" { "program" } else { "models" }
}


fn patch_prompt_field(
    state: &AppState,
    engine: Option<Engine>,
    base_kind: &str,
    field: &str,
    value: &Value,
) -> Value {
    let section = prompt_base_section(base_kind);
    match engine {
        Some(e) => store(state).patch(
            "engines",
            &format!("{}.{}.{}", e.key(), section, field),
            value,
        ),
        None => patch_um(state, section, field, value),
    }
}


fn read_prompt_field(
    state: &AppState,
    engine: Option<Engine>,
    base_kind: &str,
    field: &str,
    default: Value,
) -> Value {
    let section = prompt_base_section(base_kind);
    match engine {
        Some(e) => store(state).get(
            &format!("engines.{}.{}.{}", e.key(), section, field),
            default,
        ),
        None => store(state).get(&format!("{}.{}", section, field), default),
    }
}


fn drop_runtime_prompt(state: &AppState, engine: Option<Engine>, prompt_id: &str) {
    let cfg = store(state).load();
    let Some(um) = cfg.get("updateManager") else { return; };
    let keys: Vec<&str> = match engine {
        Some(e) => vec![e.key()],
        None => vec!["video", "image"],
    };
    let mut engines = Map::new();
    for key in keys {
        let Some(list) = um
            .get("engines")
            .and_then(|e| e.get(key))
            .and_then(|e| e.get("runtimeState"))
            .and_then(|r| r.get("prompts"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        let before = list.len();
        let kept: Vec<Value> = list
            .iter()
            .filter(|p| p.get("id").and_then(Value::as_str) != Some(prompt_id))
            .cloned()
            .collect();
        if kept.len() != before {
            engines.insert(
                key.to_string(),
                json!({"runtimeState": {"prompts": kept}}),
            );
        }
    }
    if !engines.is_empty() {
        let saved = store(state).save(&json!({"engines": Value::Object(engines)}));
        if saved.get("ok").and_then(Value::as_bool) != Some(true) {
            crate::diagnostics::log(format!(
                "update:dropPrompt:save_failed prompt_id={} saved={}",
                prompt_id, saved
            ));
        }
    }
}


fn legal_groups(engine: Engine) -> Vec<String> {
    engine.spec().groups.iter().map(|g| g.to_string()).collect()
}


#[tauri::command(rename = "getGithubMirror")]
pub fn get_github_mirror(state: State<'_, AppState>) -> Value {
    let value = um(&state).get("githubMirror").cloned().unwrap_or(json!({
        "enabled": false, "url": "", "mode": "replace"
    }));
    json!({"ok": true, "githubMirror": value, "enabled": value.get("enabled").cloned().unwrap_or(json!(false))})
}

#[tauri::command(rename = "setGithubMirror")]
pub fn set_github_mirror(
    enabled: bool, url: String, mode: String, state: State<'_, AppState>,
) -> Value {


    if !crate::constants::VALID_MIRROR_MODES.contains(&mode.as_str()) {
        return json!({"ok": false, "errors": [format!("未知的加速方式：{}", mode)]});
    }
    let mut text = url;
    if text.trim().is_empty() {
        if enabled {
            return json!({"ok": false, "errors": ["启用加速镜像前请先填写合法的镜像地址"]});
        }
        text = String::new();
    } else if !crate::config::migrate::validate_github_mirror_url(&text) {
        return json!({"ok": false, "errors": ["镜像地址格式不正确：须为 http(s)://域名[:端口]/"]});
    }
    let saved = store(&state).save(&json!({
        "githubMirror": {"enabled": enabled, "url": text, "mode": mode}
    }));
    if saved.get("ok").and_then(Value::as_bool) != Some(true) {
        return saved;
    }
    let current = um(&state).get("githubMirror").cloned().unwrap_or_else(|| json!({
        "enabled": enabled, "url": text, "mode": mode
    }));
    let cur_url = current.get("url").and_then(Value::as_str).unwrap_or("").to_string();
    let valid = !cur_url.is_empty() && crate::config::migrate::validate_github_mirror_url(&cur_url);
    let mut mirror = current.clone();
    if let Some(map) = mirror.as_object_mut() {
        map.insert("valid".into(), json!(valid));
        map.insert("hint".into(), json!(if valid || cur_url.is_empty() { "" } else { "地址格式不正确" }));
    }
    json!({"ok": true, "githubMirror": mirror})
}

#[tauri::command(rename = "setSource")]
pub fn set_source(source: String, state: State<'_, AppState>) -> Value {
    if !VALID_SOURCES.contains(&source.as_str()) {
        return json!({"ok": false, "errors": [format!("未知下载源：{}", source)]});
    }
    let saved = patch_um(&state, "source", "", &json!(source));
    if saved.get("ok").and_then(Value::as_bool) != Some(true) {
        return saved;
    }
    json!({"ok": true, "source": source})
}

#[tauri::command(rename = "setWorkflows")]
pub fn set_workflows(
    workflows: Vec<String>, video_ref: bool, full: bool, state: State<'_, AppState>,
) -> Value {

    let values: Vec<String> = WORKFLOW_ORDER
        .iter()
        .filter(|w| workflows.iter().any(|item| item == *w))
        .map(|w| w.to_string())
        .collect();
    let workflows = if values.is_empty() {
        vec!["t2va".to_string()]
    } else {
        values
    };


    let value = json!({
        "workflows": workflows.clone(), "videoRef": video_ref, "full": full
    });
    let saved = store(&state).save(&json!({
        "models": value,
        "engines": {"video": {"models": value.clone()}}
    }));
    if saved.get("ok").and_then(Value::as_bool) != Some(true) {
        return saved;
    }

    let cfg = um(&state);
    let files = crate::update::runtime::RuntimeChecker::persisted_state(&cfg, "video")
        .get("models")
        .and_then(|m| m.get("files"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let selection = crate::update::resolver::ModelCatalog::build_video(
        &files, &workflows, video_ref, full,
    );
    let estimate = crate::update::resolver::ModelCatalog::estimate_size(&selection);
    json!({
        "ok": true,
        "estimateBytes": estimate,
        "estimateLabel": crate::update::checker::human_bytes(estimate),
        "workflows": workflows,
        "videoRef": video_ref,
        "full": full,
    })
}

#[tauri::command(rename = "setVerifySha256")]
pub fn set_verify_sha256(enabled: bool, state: State<'_, AppState>) -> Value {
    let saved = patch_um(&state, "download", "verifySha256", &json!(enabled));
    if saved.get("ok").and_then(Value::as_bool) != Some(true) {
        return saved;
    }

    json!({"ok": true, "verifySha256": enabled})
}

#[tauri::command(rename = "setMaxConcurrent")]
pub fn set_max_concurrent(value: i64, state: State<'_, AppState>) -> Value {
    let clamped = crate::download::clamp_concurrency(value) as i64;
    let saved = patch_um(&state, "download", "maxConcurrent", &json!(clamped));
    if saved.get("ok").and_then(Value::as_bool) != Some(true) {
        return saved;
    }

    state.downloader.pump();
    json!({"ok": true, "maxConcurrent": clamped})
}

#[tauri::command(rename = "getDownloadConcurrency")]
pub fn get_download_concurrency(state: State<'_, AppState>) -> Value {
    let value = store(&state).get("download.maxConcurrent", json!(2));
    json!({"ok": true, "value": value, "maxConcurrent": value})
}

#[tauri::command(rename = "setDownloadConcurrency")]
pub fn set_download_concurrency(value: i64, state: State<'_, AppState>) -> Value {
    set_max_concurrent(value, state)
}

#[tauri::command(rename = "setKeepOldVersions")]
pub fn set_keep_old_versions(policy: String, state: State<'_, AppState>) -> Value {
    if !KEEP_OLD_POLICIES.contains(&policy.as_str()) {
        return json!({"ok": false, "errors": [format!("未知清理策略：{}", policy)]});
    }
    let saved = patch_um(&state, "program", "keepOldVersions", &json!(policy));
    if saved.get("ok").and_then(Value::as_bool) != Some(true) {
        return saved;
    }
    json!({"ok": true, "keepOldVersions": policy})
}

#[tauri::command(rename = "setManualVersion")]
pub fn set_manual_version(version: String, state: State<'_, AppState>) -> Value {
    let value = version.trim().to_string();
    if !value.is_empty() && (value.len() != 8 || !value.chars().all(|c| c.is_ascii_digit())) {
        return json!({"ok": false, "errors": ["版本号需为 YYYYMMDD 八位日期"]});
    }
    patch_um(&state, "program", "manualVersion", &json!(value))
}


fn emit_prompts(state: &AppState, result_value: &Value) {
    let bus = state.bus.clone();
    if let Some(prompts) = result_value.get("prompts").and_then(Value::as_array) {
        for prompt in prompts {
            let _ = bus.emit_raw(crate::events::KIND_PROMPT, prompt.clone());
        }
    }
}


#[tauri::command(rename = "checkNow")]
pub fn check_now(state: State<'_, AppState>) -> Value {
    crate::diagnostics::log("update:checkNow:enter");
    let um = um(&state);
    let bus = state.bus.clone();
    let mut engines = serde_json::Map::new();
    let mut errors: Vec<String> = Vec::new();
    let mut offline = false;
    let mut checked_at: f64 = 0.0;
    for engine in crate::engine::ENGINE_ORDER {

        let result = tauri::async_runtime::block_on(
            state.checker.check(engine.key(), &um, &state.config_store),
        );
        crate::diagnostics::log(format!(
            "update:checkNow:engine={} ok={} offline={} program_remote={} models_remote={}",
            result.engine,
            result.ok,
            result.offline,
            result.state["program"]["remote"].as_str().unwrap_or(""),
            result.state["models"]["remote"].as_str().unwrap_or("")
        ));
        emit_prompts(&state, &result.state);
        let payload = state.checker.check_state_payload(&result, true);
        let _ = bus.emit_check_state(payload);
        for error in &result.errors {
            if !errors.contains(error) {
                errors.push(error.clone());
            }
        }
        offline = offline || result.offline;
        checked_at = checked_at.max(
            result.state.get("checkedAt").and_then(Value::as_f64).unwrap_or(0.0),
        );
        engines.insert(result.engine.clone(), result.state);
    }
    let _ = bus.emit_check_state(state.checker.all_state_payload(checked_at));
    crate::diagnostics::log(format!(
        "update:checkNow:exit ok={} errors={}",
        errors.is_empty(),
        errors.len()
    ));
    json!({
        "ok": errors.is_empty(),
        "checked": true,
        "engines": engines,
        "errors": errors,
        "offline": offline,
    })
}


#[tauri::command(rename = "checkNowEngine")]
pub fn check_now_engine(engine: String, state: State<'_, AppState>) -> Value {
    let e = engine_of(&engine);
    let um = um(&state);
    crate::diagnostics::log(format!("update:checkNowEngine:enter engine={}", e.key()));

    let result = tauri::async_runtime::block_on(
        state.checker.check(e.key(), &um, &state.config_store),
    );
    emit_prompts(&state, &result.state);
    let payload = state.checker.check_state_payload(&result, false);
    let _ = state.bus.emit_check_state(payload);
    crate::diagnostics::log(format!(
        "update:checkNowEngine:exit engine={} ok={} offline={} errors={}",
        e.key(),
        result.ok,
        result.offline,
        result.errors.len()
    ));
    let mut response = json!({
        "ok": result.ok,
        "engine": result.engine,
        "state": result.state,
        "checked": true,
    });
    if !result.errors.is_empty() {
        response["errors"] = json!(result.errors);
    }
    response
}


pub fn prompt_target(prompt_id: &str, payload: &Value) -> (String, Option<Engine>, String) {
    let object_kind = payload.get("object").and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            let mut parts = prompt_id.rsplitn(3, '-');
            let scenario = parts.next().unwrap_or("");
            let base = parts.next().unwrap_or("");
            let engine = parts.next();
            if matches!(scenario, "missing" | "outdated") && !base.is_empty() {
                match engine {
                    Some(engine) if !engine.is_empty() => format!("{}-{}", engine, base),
                    _ => base.to_string(),
                }
            } else {
                prompt_id.to_string()
            }
        });

    let fallback_kind = object_kind.clone();

    if let Some((candidate, kind)) = object_kind.rsplit_once('-') {

        let candidate_key = engine_key(candidate).to_string();
        let kind = kind.to_string();
        if ["video", "image"].contains(&candidate_key.as_str())
            && matches!(kind.as_str(), "program" | "model" | "models")
        {
            return (object_kind, Some(engine_of(&candidate_key)), kind);
        }
    }
    (object_kind, None, fallback_kind)
}

#[tauri::command(rename = "resolvePrompt")]
pub fn resolve_prompt(
    prompt_id: String, action: String, payload: Value, state: State<'_, AppState>,
) -> Value {
    let (object_kind, prompt_engine, base_kind) = prompt_target(&prompt_id, &payload);
    let version = payload.get("version").and_then(Value::as_str).unwrap_or("");
    crate::diagnostics::log(format!(
        "update:resolvePrompt:enter prompt_id={} action={} object={} engine={} kind={} version={}",
        prompt_id, action, object_kind,
        prompt_engine.map(|e| e.key()).unwrap_or(""),
        base_kind, version
    ));


    if matches!(action.as_str(), "download" | "downloadAll") {
        let queued = match prompt_engine {
            Some(engine) => {
                let mut groups = Vec::new();
                if matches!(base_kind.as_str(), "model" | "models") {
                    groups = um(&state)
                        .get("engines").and_then(|e| e.get(engine.key()))
                        .and_then(|e| e.get("models")).and_then(|m| m.get("selectedGroups"))
                        .and_then(Value::as_array)
                        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
                        .unwrap_or_default();
                }
                enqueue_download_engine(
                    engine.key().to_string(), base_kind.clone(), version.to_string(),
                    Some(groups), state,
                )
            }
            None => enqueue_download(base_kind.clone(), version.to_string(), state),
        };
        let ok = queued.get("ok").and_then(Value::as_bool).unwrap_or(false);
        let task_id = queued.get("task_id").and_then(Value::as_str).unwrap_or("").to_string();
        crate::diagnostics::log(format!(
            "update:resolvePrompt:enqueue prompt_id={} action={} engine={} kind={} version={} task={} ok={}",
            prompt_id, action,
            prompt_engine.map(|e| e.key()).unwrap_or(""),
            base_kind, version, task_id, ok
        ));
        if !ok {
            return queued;
        }
        let mut result = json!({
            "ok": true, "next": "download", "id": task_id,
            "engine": prompt_engine.map(|e| e.key()).unwrap_or(""),
        });
        if let Some(map) = result.as_object_mut() {
            map.insert("kind".into(), json!(base_kind));
        }
        return result;
    }


    let prompt = json!({"id": prompt_id, "object": object_kind});
    let now = now_ts();
    let mut result = crate::update::checker::resolve_action(&prompt, &action, version, now);
    if result.get("ok").and_then(Value::as_bool) == Some(false) {
        return result;
    }
    match action.as_str() {
        "snooze" => {
            if let Some(patch) = result.get("patch").cloned() {
                let key = patch.get("key").and_then(Value::as_str).unwrap_or("snoozeUntil");
                let value = patch.get("value").cloned().unwrap_or_else(|| json!(now + 86400.0));
                let saved = patch_prompt_field(&state, prompt_engine, &base_kind, key, &value);
                if saved.get("ok").and_then(Value::as_bool) != Some(true) {
                    return saved;
                }
            }
            drop_runtime_prompt(&state, prompt_engine, &prompt_id);
            result["ok"] = json!(true);
        }
        "ignore" => {
            if let Some(patch) = result.get("patch").cloned() {
                let key = patch.get("key").and_then(Value::as_str).unwrap_or("ignoreRevisions");
                let current = read_prompt_field(&state, prompt_engine, &base_kind, key, json!([]));
                let mut list = current.as_array().cloned().unwrap_or_default();
                if !version.is_empty() && !list.iter().any(|v| v.as_str() == Some(version)) {
                    list.push(json!(version));
                }
                let saved = patch_prompt_field(&state, prompt_engine, &base_kind, key, &json!(list));
                if saved.get("ok").and_then(Value::as_bool) != Some(true) {
                    return saved;
                }
            }
            drop_runtime_prompt(&state, prompt_engine, &prompt_id);
            result["ok"] = json!(true);
        }
        "specify" => {
            result["ok"] = json!(true);
            result["next"] = json!("location");
        }
        "browser" => {
            let url = payload.get("url").and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| payload.get("page").and_then(Value::as_str).filter(|s| !s.is_empty()))
                .unwrap_or("")
                .to_string();
            if !url.is_empty() {
                if let Err(err) = open_external_url(&url) {
                    return json!({"ok": false, "errors": [format!("打开浏览器失败：{}", err)]});
                }
            }
            result["ok"] = json!(true);
            result["next"] = json!("browser");
            result["url"] = json!(url);
        }
        "switch_source" => {
            let saved = patch_um(&state, "source", "", &json!("modelscope"));
            if saved.get("ok").and_then(Value::as_bool) != Some(true) {
                return saved;
            }
            result["ok"] = json!(true);
            result["next"] = json!("switch_source");
        }
        "retry_source" => {
            result["ok"] = json!(true);
            result["next"] = json!("retry");
        }
        "cancel" => {
            result["ok"] = json!(true);
            result["next"] = json!("cancelled");
        }
        _ => {
            result["ok"] = json!(true);
        }
    }
    crate::diagnostics::log(format!(
        "update:resolvePrompt:result prompt_id={} action={} ok={} next={}",
        prompt_id, action,
        result.get("ok").and_then(Value::as_bool).unwrap_or(false),
        result.get("next").and_then(Value::as_str).unwrap_or("")
    ));
    result
}

#[tauri::command(rename = "clearSnooze")]
pub fn clear_snooze(kind: String, state: State<'_, AppState>) -> Value {
    let section = prompt_base_section(if kind == "program" { "program" } else { "models" });
    let mut leaf = Map::new();
    leaf.insert(section.to_string(), json!({"snoozeUntil": 0}));
    let leaf = Value::Object(leaf);
    let mut engines = Map::new();
    for key in ["video", "image"] {
        engines.insert(key.to_string(), leaf.clone());
    }
    let mut patch = Map::new();
    patch.insert("engines".to_string(), Value::Object(engines));
    patch.insert(section.to_string(), json!({"snoozeUntil": 0}));
    store(&state).save(&Value::Object(patch))
}

#[tauri::command(rename = "clearIgnore")]
pub fn clear_ignore(kind: String, state: State<'_, AppState>) -> Value {
    let section = prompt_base_section(if kind == "program" { "program" } else { "models" });
    let field = if kind == "program" { "ignoreVersions" } else { "ignoreRevisions" };
    let mut inner = Map::new();
    inner.insert(field.to_string(), json!([]));
    let inner = Value::Object(inner);
    let mut leaf = Map::new();
    leaf.insert(section.to_string(), inner.clone());
    let leaf = Value::Object(leaf);
    let mut engines = Map::new();
    for key in ["video", "image"] {
        engines.insert(key.to_string(), leaf.clone());
    }
    let mut patch = Map::new();
    patch.insert("engines".to_string(), Value::Object(engines));
    patch.insert(section.to_string(), inner);
    store(&state).save(&Value::Object(patch))
}


fn commit_task(
    task: crate::download::DownloadTask,
    um: &Value,
    state: &AppState,
    entry: &str,
) -> Result<Value, String> {
    let engine = task.engine;
    let root = crate::download::models_task::engine_model_root_under(
        &crate::constants::app_dir(),
        um,
        engine,
    );
    let free = crate::update::task_builder::precheck_disk(task.total, &root)?;
    let id = task.id;
    let resolved_version = task.version.clone();
    let task_kind = task.kind.as_str().to_string();
    crate::update::task_builder::log_task(&task, entry);
    crate::diagnostics::log(format!(
        "update:freeBytes engine={} path={} bytes={} need={}",
        engine.key(),
        root.display(),
        free,
        task.total
    ));
    crate::diagnostics::log(format!(
        "update:commit task={} kind={} engine={} version={} files={} first_file={} first_url={}",
        id,
        task_kind,
        engine.key(),
        resolved_version,
        task.files.len(),
        task.files.first().map(|f| f.path.as_str()).unwrap_or(""),
        crate::download::resume::log_safe_url(
            task.files.first().map(|f| f.url.as_str()).unwrap_or("")
        )
    ));
    state.downloader.enqueue(task);
    let id_text = id.to_string();
    let queued = state.downloader.snapshots().iter().any(|t| {
        t.get("id").and_then(Value::as_str) == Some(id_text.as_str())
    });
    crate::diagnostics::log(format!(
        "update:commit:result task={} engine={} queued={} active={}",
        id,
        engine.key(),
        queued,
        state.downloader.active_count()
    ));
    Ok(json!({
        "ok": true,
        "task_id": id.to_string(),
        "kind": task_kind,
        "engine": engine.key(),
        "version": resolved_version,
        "queued": queued,
    }))
}


#[tauri::command(rename = "enqueueDownload")]
pub fn enqueue_download(kind: String, version: String, state: State<'_, AppState>) -> Value {
    crate::diagnostics::log(format!(
        "update:enqueueDownload:enter kind={} version={}",
        kind, version
    ));
    let um = um(&state);
    let engine = Engine::Video;
    let built = match kind.as_str() {
        "program" => crate::update::task_builder::build_program_task(engine, &um, &version),
        "model" | "models" => crate::update::task_builder::build_model_task(engine, &um, &version, None),
        _ => {
            let message = format!("未知下载类型：{}", kind);
            crate::diagnostics::log(format!(
                "update:enqueueDownload:rejected kind={} version={} reason={}",
                kind, version, message
            ));
            return json!({"ok": false, "errors": [message]});
        }
    };
    let task = match built {
        Ok(task) => task,
        Err(err) => {
            crate::diagnostics::log(format!(
                "update:enqueueDownload:rejected kind={} version={} reason={}",
                kind, version, err
            ));
            return json!({"ok": false, "errors": [err]});
        }
    };
    match commit_task(task, &um, &state, "entry=enqueueDownload") {
        Ok(result) => result,
        Err(err) => {
            crate::diagnostics::log(format!(
                "update:enqueueDownload:rejected kind={} version={} reason={}",
                kind, version, err
            ));
            json!({"ok": false, "errors": [err]})
        }
    }
}


#[tauri::command(rename = "enqueueDownloadEngine")]
pub fn enqueue_download_engine(
    engine: String, kind: String, version: String, groups: Option<Vec<String>>,
    state: State<'_, AppState>,
) -> Value {


    let groups = groups.unwrap_or_default();
    crate::diagnostics::log(format!(
        "update:enqueueDownloadEngine:enter engine={} kind={} version={} groups={}",
        engine, kind, version, groups.len()
    ));
    let e = engine_of(&engine);
    if e == Engine::Video {
        return enqueue_download(kind, version, state);
    }
    let um = um(&state);
    let built = match kind.as_str() {
        "program" => crate::update::task_builder::build_program_task(e, &um, &version),
        "model" | "models" => {
            crate::update::task_builder::build_model_task(e, &um, &version, Some(&groups))
        }
        _ => {
            let message = format!("未知下载类型：{}", kind);
            crate::diagnostics::log(format!(
                "update:enqueueDownloadEngine:rejected engine={} kind={} version={} reason={}",
                e.key(), kind, version, message
            ));
            return json!({"ok": false, "errors": [message]});
        }
    };
    let selected_count = groups.len();
    let task = match built {
        Ok(task) => task,
        Err(err) => {
            crate::diagnostics::log(format!(
                "update:enqueueDownloadEngine:rejected engine={} kind={} version={} groups={} reason={}",
                e.key(), kind, version, selected_count, err
            ));
            return json!({"ok": false, "errors": [err]});
        }
    };
    match commit_task(task, &um, &state, "entry=enqueueDownloadEngine") {
        Ok(mut result) => {
            if let Value::Object(map) = &mut result {
                map.insert("groupsSelected".into(), json!(selected_count));
            }
            crate::diagnostics::log(format!(
                "update:enqueueDownloadEngine:ok engine={} kind={} version={} task={} queued={}",
                e.key(), kind, version,
                result.get("task_id").and_then(Value::as_str).unwrap_or(""),
                result.get("queued").and_then(Value::as_bool).unwrap_or(false)
            ));
            result
        }
        Err(err) => {
            crate::diagnostics::log(format!(
                "update:enqueueDownloadEngine:rejected engine={} kind={} version={} reason={}",
                e.key(), kind, version, err
            ));
            json!({"ok": false, "errors": [err]})
        }
    }
}

#[tauri::command(rename = "setSourceEngine")]
pub fn set_source_engine(source: String, engine: String, state: State<'_, AppState>) -> Value {
    if !VALID_SOURCES.contains(&source.as_str()) {
        return json!({"ok": false, "errors": [format!("未知下载源：{}", source)]});
    }
    let key = engine_key(&engine);

    let mut engine_node = Map::new();
    engine_node.insert("source".into(), json!(source));
    let mut engines = Map::new();
    engines.insert(key.to_string(), Value::Object(engine_node));
    let saved = store(&state).save(&json!({
        "source": source,
        "engines": Value::Object(engines),
    }));
    if saved.get("ok").and_then(Value::as_bool) != Some(true) {
        return saved;
    }
    json!({"ok": true, "source": source, "engine": key})
}

#[tauri::command(rename = "setSelectedGroups")]
pub fn set_selected_groups(engine: String, groups: Vec<String>, state: State<'_, AppState>) -> Value {
    let key = engine_key(&engine);
    let legal = legal_groups(engine_of(key));
    let values: Vec<String> = groups
        .into_iter()
        .filter(|g| legal.iter().any(|item| item == g))
        .collect();
    let saved = patch_um(
        &state, "engines", &format!("{}.models.selectedGroups", key), &json!(values),
    );
    if saved.get("ok").and_then(Value::as_bool) != Some(true) {
        return saved;
    }
    json!({"ok": true, "engine": key, "selectedGroups": values})
}


fn parse_task_id(task_id: &str, method: &str) -> Result<uuid::Uuid, Value> {
    match uuid::Uuid::parse_str(task_id) {
        Ok(v) => Ok(v),
        Err(_) => {
            crate::diagnostics::log(format!(
                "update:{}:rejected task_id={} reason=invalid_uuid", method, task_id
            ));
            Err(json!({"ok": false, "errors": ["无效的任务 ID"]}))
        }
    }
}


#[tauri::command(rename = "pauseDownload")]
pub fn pause_download(task_id: String, state: State<'_, AppState>) -> Value {
    crate::diagnostics::log(format!(
        "update:pauseDownload:enter task_id={} active={}",
        task_id,
        state.downloader.active_count()
    ));
    let id = match parse_task_id(&task_id, "pauseDownload") {
        Ok(v) => v,
        Err(err) => return err,
    };
    let ok = state.downloader.cancel(id);
    crate::diagnostics::log(format!(
        "download:pause task_id={} ok={} active={}",
        task_id,
        ok,
        state.downloader.active_count()
    ));
    json!({"ok": ok, "task_id": task_id})
}


#[tauri::command(rename = "cancelDownload")]
pub fn cancel_download(task_id: String, state: State<'_, AppState>) -> Value {
    delete_download_task_inner(&task_id, &state, "cancelDownload")
}


#[tauri::command(rename = "deleteDownloadTask")]
pub fn delete_download_task(task_id: String, state: State<'_, AppState>) -> Value {
    delete_download_task_inner(&task_id, &state, "deleteDownloadTask")
}


fn delete_download_task_inner(task_id: &str, state: &AppState, method: &str) -> Value {
    crate::diagnostics::log(format!(
        "update:{}:enter task_id={} active={}",
        method,
        task_id,
        state.downloader.active_count()
    ));
    let id = match parse_task_id(task_id, method) {
        Ok(v) => v,
        Err(err) => return err,
    };
    match state.downloader.delete_task(id) {
        Ok(result) => {
            let value = json!({
                "ok": true,
                "task_id": task_id,
                "parts_removed": result.parts_removed,
                "bytes_freed": result.bytes_freed,
            });
            crate::diagnostics::log(format!(
                "update:{}:result task_id={} ok=true active={} parts_removed={} bytes_freed={}",
                method,
                task_id,
                state.downloader.active_count(),
                result.parts_removed,
                result.bytes_freed
            ));
            value
        }
        Err(err) => {
            crate::diagnostics::log(format!(
                "update:{}:result task_id={} ok=false error={} active={}",
                method,
                task_id,
                err,
                state.downloader.active_count()
            ));
            json!({"ok": false, "task_id": task_id, "errors": [err]})
        }
    }
}

#[tauri::command(rename = "retryDownload")]
pub fn retry_download(task_id: String, state: State<'_, AppState>) -> Value {
    crate::diagnostics::log(format!(
        "update:retryDownload:enter task_id={} active={}",
        task_id,
        state.downloader.active_count()
    ));
    let id = match uuid::Uuid::parse_str(&task_id) {
        Ok(v) => v,
        Err(_) => {
            crate::diagnostics::log(format!(
                "update:retryDownload:rejected task_id={} reason=invalid_uuid", task_id
            ));
            return json!({"ok": false, "errors": ["无效的任务 ID"]});
        }
    };
    let ok = state.downloader.retry(id);
    crate::diagnostics::log(format!(
        "update:retryDownload:result task_id={} ok={} active={}",
        task_id,
        ok,
        state.downloader.active_count()
    ));
    json!({"ok": ok, "task_id": task_id})
}

#[tauri::command(rename = "clearFinishedDownloads")]
pub fn clear_finished_downloads(state: State<'_, AppState>) -> Value {
    let n = crate::download::DownloadManager::clear_finished(&state.downloader);
    json!({"ok": true, "cleared": n})
}

#[tauri::command(rename = "getEngineState")]
pub fn get_engine_state(engine: String, state: State<'_, AppState>) -> Value {
    let e = engine_of(&engine);
    let cfg = um(&state);
    let spec = crate::engine::spec_for_key(e.key());
    let root = crate::download::models_task::engine_model_root_under(
        &crate::constants::app_dir(),
        &cfg,
        e,
    );
    let groups: Vec<String> = spec.groups.iter().map(|g| g.to_string()).collect();
    let installed = crate::update::resolver::ModelCatalog::install_status_engine(
        &root, e.key(), &groups,
    );
    let tasks = state.downloader.snapshots();
    let mut result = state.checker.project(e.key(), &cfg, json!(installed), &tasks);


    let free = crate::util::path::free_space_cached(&root);
    let mut by_engine = Map::new();
    for other in crate::engine::ENGINE_ORDER {
        let other_root = crate::download::models_task::engine_model_root_under(
            &crate::constants::app_dir(),
            &cfg,
            other,
        );
        by_engine.insert(
            other.key().to_string(),
            json!(crate::util::path::free_space_cached(&other_root)),
        );
    }
    if let Value::Object(map) = &mut result {
        map.insert("freeBytes".into(), json!(free));
        map.insert("freeBytesByEngine".into(), Value::Object(by_engine));
        map.insert("modelRoot".into(), json!(root.to_string_lossy().into_owned()));
        map.insert("version".into(), json!(crate::VERSION));
    }
    crate::diagnostics::log(format!(
        "update:freeBytes engine={} path={} bytes={} freeBytesByEngine={}",
        e.key(),
        root.display(),
        free,
        result.get("freeBytesByEngine").cloned().unwrap_or(json!({}))
    ));
    result
}

#[tauri::command(rename = "openDownloadPage")]
pub fn open_download_page(kind: String, state: State<'_, AppState>) -> Value {
    let cfg = um(&state);
    let url = if kind == "program" {
        let remote = crate::update::runtime::RuntimeChecker::persisted_state(&cfg, "video")
            .get("program")
            .and_then(|p| p.get("remote"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        format!("https://github.com/nihui/h3-ncnn-vulkan/releases/tag/{}", remote)
    } else {
        let source = cfg.get("source").and_then(Value::as_str).unwrap_or("modelscope");
        if source == "huggingface" {
            format!("https://huggingface.co/{}", Engine::Video.spec().hf_repo)
        } else {
            format!("https://www.modelscope.cn/models/{}", Engine::Video.spec().ms_repo)
        }
    };
    if let Err(err) = open_external_url(&url) {
        return json!({"ok": false, "errors": [format!("打开浏览器失败：{}", err)]});
    }
    json!({"ok": true, "url": url})
}

#[tauri::command(rename = "chooseLocation")]
pub fn choose_location(_kind: String, _state: State<'_, AppState>) -> Value {

    json!({"ok": false, "errors": ["未选择路径"]})
}

#[tauri::command(rename = "confirmLocation")]
fn parse_location_kind(kind: &str) -> Option<(Option<Engine>, &'static str)> {
    match kind {
        "program" => Some((None, "program")),
        "model" | "models" => Some((None, "models")),
        _ => {
            let (engine_part, kind_part) = kind.rsplit_once('-')?;
            let engine = match engine_part {
                "video" => Engine::Video,
                "image" => Engine::Image,
                _ => return None,
            };
            let base = match kind_part {
                "program" => "program",
                "model" | "models" => "models",
                _ => return None,
            };
            Some((Some(engine), base))
        }
    }
}


#[tauri::command(rename = "confirmLocation")]
pub fn confirm_location(
    kind: String, path: String, force: bool, state: State<'_, AppState>,
) -> Value {
    let Some((kind_engine, base_kind)) = parse_location_kind(&kind) else {
        return json!({"ok": false, "errors": [format!("未知位置类型：{}", kind)]});
    };
    let target = path.trim().to_string();
    let mut warnings: Vec<String> = Vec::new();
    if base_kind == "program" {
        let engine = kind_engine.unwrap_or(Engine::Video);
        let candidate = Path::new(&target);
        let base = candidate.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let expected_exe = engine.spec().exe;
        if !candidate.is_file() || !base.eq_ignore_ascii_case(expected_exe) {
            return json!({
                "ok": false,
                "errors": [format!("请选择名为 {} 的可执行文件", expected_exe)]
            });
        }
        let directory = candidate
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let version = crate::update::resolver::VersionResolver::parse_program_tag(&directory, engine.key());
        let saved = if kind_engine.is_some() {
            let mut engine_node = Map::new();
            engine_node.insert("cliDir".to_string(), json!(directory));
            engine_node.insert("version".to_string(), json!(version));
            let mut engines = Map::new();
            engines.insert(engine.key().to_string(), Value::Object(engine_node));
            let mut patch = Map::new();
            patch.insert("engines".to_string(), Value::Object(engines));
            if engine == Engine::Video {
                patch.insert("program".to_string(), json!({"cliDir": directory, "version": version}));
            }
            store(&state).save(&Value::Object(patch))
        } else {
            store(&state).save(&json!({
                "program": {"cliDir": directory, "version": version}
            }))
        };
        if saved.get("ok").and_then(Value::as_bool) != Some(true) {
            return saved;
        }
        return json!({
            "ok": true, "version": version, "warnings": warnings, "note": "下次启动生效"
        });
    }
    let engine = kind_engine.unwrap_or(Engine::Video);
    let key = engine.key();
    let target_path = Path::new(&target);
    if !target_path.is_dir() {
        return json!({"ok": false, "errors": ["所选路径不是有效目录"]});
    }
    let cfg = um(&state);
    let emodels = cfg
        .get("engines")
        .and_then(|e| e.get(key))
        .and_then(|e| e.get("models"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let legacy_models = cfg.get("models").cloned().unwrap_or_else(|| json!({}));
    let field_value = |name: &str| -> Option<Value> {
        if let Some(value) = emodels.get(name) {
            return Some(value.clone());
        }
        if key == "video" {
            legacy_models.get(name).cloned()
        } else {
            None
        }
    };
    let groups = if key == "image" {
        let groups: Vec<String> = engine.spec().groups.iter().map(|g| g.to_string()).collect();
        crate::update::resolver::ModelCatalog::install_status_engine(target_path, key, &groups)
    } else {
        let workflows: Vec<String> = field_value("workflows")
            .and_then(|value| value.as_array().cloned())
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .filter(|list| !list.is_empty())
            .unwrap_or_else(|| vec!["t2va".to_string()]);
        let video_ref = field_value("videoRef").and_then(|v| v.as_bool()).unwrap_or(true);
        let full = field_value("full").and_then(|v| v.as_bool()).unwrap_or(false);
        crate::update::resolver::ModelCatalog::install_status_video(
            target_path, &workflows, video_ref, full,
        )
    };
    if !groups.values().any(|v| *v) {
        warnings.push("目录可能不完整：未发现所选档位的关键模型文件".to_string());
        if !force {
            return json!({
                "ok": false, "errors": warnings.clone(), "warnings": warnings, "needForce": true
            });
        }
    }
    let revision = crate::update::runtime::RuntimeChecker::persisted_state(&cfg, key)
        .get("models")
        .and_then(|m| m.get("remote"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let normalized = crate::util::path::normalize_path(&target);
    let normalized_str = normalized.to_string_lossy().into_owned();
    let saved = if kind_engine.is_some() {
        let existing_rev = emodels.get("revision").and_then(Value::as_str).unwrap_or("");
        let mut engine_patch = Map::new();
        engine_patch.insert("modelRoot".into(), json!(normalized_str));
        if !revision.is_empty() && existing_rev.is_empty() {
            engine_patch.insert("models".into(), json!({"revision": revision.clone()}));
        }
        let mut engines = Map::new();
        engines.insert(key.to_string(), Value::Object(engine_patch));
        store(&state).save(&json!({"engines": Value::Object(engines)}))
    } else {
        let existing_rev = legacy_models.get("revision").and_then(Value::as_str).unwrap_or("");
        let mut patch_models = Map::new();
        patch_models.insert("root".into(), json!(normalized_str));
        if !revision.is_empty() && existing_rev.is_empty() {
            patch_models.insert("revision".into(), json!(revision.clone()));
        }
        store(&state).save(&json!({"models": Value::Object(patch_models)}))
    };
    if saved.get("ok").and_then(Value::as_bool) != Some(true) {
        return saved;
    }
    json!({"ok": true, "version": revision, "warnings": warnings})
}


pub const COMMAND_NAMES: &[&str] = &[
    "getUpdateState", "pollUpdateEvents", "checkNow", "resolvePrompt",
    "getGithubMirror", "setGithubMirror", "setSource", "setWorkflows",
    "setVerifySha256", "setMaxConcurrent", "getDownloadConcurrency",
    "setDownloadConcurrency", "setKeepOldVersions", "chooseLocation",
    "confirmLocation", "enqueueDownload", "checkNowEngine", "setSourceEngine",
    "enqueueDownloadEngine", "getEngineState", "setSelectedGroups",
    "pauseDownload", "cancelDownload", "deleteDownloadTask",
    "retryDownload", "clearFinishedDownloads", "clearSnooze",
    "clearIgnore", "setManualVersion", "openDownloadPage",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::DownloadManager;
    use std::sync::Arc;


    #[test]
    fn p04_program_enqueue_all_engines_with_snapshots() {
        let tag = "20261201";
        let urls = [
            ("https://github.com/nihui/h3-ncnn-vulkan/releases/download/20261201/h3-ncnn-vulkan-20261201-windows.zip", "h3-ncnn-vulkan-20261201-windows.zip"),
            ("https://github.com/nihui/h3image-ncnn-vulkan/releases/download/20261201/h3image-ncnn-vulkan-20261201-windows.zip", "h3image-ncnn-vulkan-20261201-windows.zip"),
        ];
        let mut engines = serde_json::Map::new();
        for (engine, (url, _)) in crate::engine::ENGINE_ORDER.iter().zip(urls.iter()) {
            engines.insert(engine.key().to_string(), json!({
                "program": {"remote": tag, "url": url},
                "runtimeState": {"program": {
                    "remote": tag, "size": 13327163, "url": url,
                    "published": "2026-12-01T00:00:00Z",
                }},
            }));
        }
        let um = json!({"source": "modelscope", "engines": engines});

        let dir = std::env::temp_dir().join(format!("h3-p04-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(ConfigStore::new(dir.join("config.json")));
        let manager = Arc::new(DownloadManager::new(store, None, dir.clone()));

        for (engine, (url, name)) in crate::engine::ENGINE_ORDER.iter().zip(urls.iter()) {
            let task = crate::update::task_builder::build_program_task(*engine, &um, tag)
                .unwrap_or_else(|err| panic!("{} program 构建失败: {}", engine.key(), err));
            assert_eq!(task.kind, crate::download::TaskKind::Program);
            assert_eq!(task.files.len(), 1);
            assert_eq!(&task.files[0].name, name);
            assert_eq!(&task.files[0].url, url);
            assert_eq!(task.total, 13327163);
            let id = manager.enqueue(task);
            let id_text = id.to_string();
            let snapshot = manager.snapshots().into_iter()
                .find(|t| t.get("id").and_then(Value::as_str) == Some(id_text.as_str()))
                .unwrap_or_else(|| panic!("{} program 未出现在 snapshots", engine.key()));
            assert_eq!(snapshot["kind"], json!("program"));
            assert_eq!(snapshot["engine"], json!(engine.key()));
            assert_eq!(snapshot["version"], json!(tag));
            assert_eq!(snapshot["total"], json!(13327163));
            manager.cancel(id);
        }
        std::fs::remove_dir_all(&dir).ok();
    }


    #[test]
    fn p05_prompt_target_routes_engine_and_legacy() {
        let (object, engine, kind) = prompt_target("image-program-missing", &json!({}));
        assert_eq!(object, "image-program");
        assert_eq!(engine, Some(Engine::Image));
        assert_eq!(kind, "program");

        let (object, engine, kind) = prompt_target("program-missing", &json!({}));
        assert_eq!(object, "program");
        assert_eq!(engine, None);
        assert_eq!(kind, "program");

        let (object, engine, kind) = prompt_target("model-missing", &json!({}));
        assert_eq!(object, "model");
        assert_eq!(engine, None);
        assert_eq!(kind, "model");


        let (_, engine, kind) = prompt_target("anything", &json!({"object": "image-model"}));
        assert_eq!(engine, Some(Engine::Image));
        assert_eq!(kind, "model");
    }


    #[test]
    fn p05_prompt_download_builds_and_enqueues_program_task() {
        let tag = "20261118";
        let url = "https://github.com/nihui/h3image-ncnn-vulkan/releases/download/20261118/h3image-ncnn-vulkan-20261118-windows.zip";
        let um = json!({
            "source": "modelscope",
            "engines": {"image": {
                "program": {"remote": tag, "url": url},
                "runtimeState": {"program": {
                    "remote": tag, "size": 5414650, "url": url,
                    "published": "2026-11-18T00:00:00Z",
                }},
            }},
        });

        let (_, prompt_engine, kind) = prompt_target("image-program-missing", &json!({}));
        let engine = prompt_engine.expect("image-program prompt 必须路由到 IMAGE 引擎");
        assert_eq!(kind, "program");
        let task = crate::update::task_builder::build_program_task(engine, &um, tag)
            .unwrap_or_else(|err| panic!("prompt program 任务构建失败: {}", err));
        assert_eq!(task.total, 5414650);

        let dir = std::env::temp_dir().join(format!("h3-p05-prompt-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(ConfigStore::new(dir.join("config.json")));
        let manager = Arc::new(DownloadManager::new(store, None, dir.clone()));
        let id = manager.enqueue(task);
        let id_text = id.to_string();
        let snapshot = manager.snapshots().into_iter()
            .find(|t| t.get("id").and_then(Value::as_str) == Some(id_text.as_str()))
            .expect("prompt 直接下载的任务未出现在 snapshots");
        assert_eq!(snapshot["kind"], json!("program"));
        assert_eq!(snapshot["engine"], json!("image"));
        assert_eq!(snapshot["version"], json!(tag));
        assert_eq!(snapshot["total"], json!(5414650));
        manager.cancel(id);
        std::fs::remove_dir_all(&dir).ok();
    }


    #[test]
    fn engine_prompt_targets_use_engine_sections() {
        let (_, engine, kind) = prompt_target("image-model-outdated", &json!({"object": "image-model"}));
        assert_eq!(engine, Some(Engine::Image));
        assert_eq!(kind, "model");
        assert_eq!(prompt_base_section(&kind), "models");
        let (_, engine, kind) = prompt_target("video-program-outdated", &json!({"object": "video-program"}));
        assert_eq!(engine, Some(Engine::Video));
        assert_eq!(kind, "program");
        assert_eq!(prompt_base_section(&kind), "program");
    }

    #[test]
    fn location_kind_parses_engine_and_legacy() {
        assert_eq!(parse_location_kind("program"), Some((None, "program")));
        assert_eq!(parse_location_kind("model"), Some((None, "models")));
        assert_eq!(parse_location_kind("image-program"), Some((Some(Engine::Image), "program")));
        assert_eq!(parse_location_kind("video-model"), Some((Some(Engine::Video), "models")));
        assert_eq!(parse_location_kind("unknown-kind"), None);
    }

    #[test]
    fn external_url_rejects_non_http_schemes() {
        assert!(open_external_url("").is_err());
        assert!(open_external_url("file:///C:/Windows/System32/calc.exe").is_err());
        assert!(open_external_url("javascript:alert(1)").is_err());
    }

    #[test]
    fn p04_groups_option_accepts_missing_key() {


        #[derive(serde::Deserialize, Debug, PartialEq)]
        struct CommandArgs {
            groups: Option<Vec<String>>,
        }
        let missing: CommandArgs = serde_json::from_value(json!({})).unwrap();
        assert_eq!(missing.groups, None);
        let explicit: CommandArgs = serde_json::from_value(json!({"groups": ["base"]})).unwrap();
        assert_eq!(explicit.groups, Some(vec!["base".to_string()]));
    }
}
