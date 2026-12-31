

use serde_json::{json, Value};

use crate::engine::{engine_key, Engine};


const BACKOFF_SECONDS: [i64; 4] = [0, 3600, 21600, 86400];

const SNOOZE_SECONDS: i64 = 24 * 3600;


pub fn should_check(
    um: &Value,
    kind: &str,
    ignore_snooze: bool,
    now: f64,
) -> bool {
    if ignore_snooze {
        return true;
    }
    let auto_check = um.get("autoCheck").and_then(Value::as_bool).unwrap_or(true);
    if !auto_check {
        return false;
    }
    let section = um.get(kind);
    let snooze_until = section
        .and_then(|s| s.get("snoozeUntil"))
        .map(json_to_f64)
        .unwrap_or(0.0);
    if now < snooze_until {
        return false;
    }
    let fail_backoff = section
        .and_then(|s| s.get("failBackoff"))
        .map(json_to_i64)
        .unwrap_or(0)
        .clamp(0, BACKOFF_SECONDS.len() as i64 - 1) as usize;
    if fail_backoff > 0 {
        let last_check = section
            .and_then(|s| s.get("lastCheck"))
            .map(json_to_f64)
            .unwrap_or(0.0);
        if now - last_check < BACKOFF_SECONDS[fail_backoff] as f64 {
            return false;
        }
    }
    true
}


pub fn record_result_fields(um: &Value, kind: &str, ok: bool, now: f64) -> Value {
    if ok {
        return json!({"lastCheck": now, "failBackoff": 0, "failCount": 0});
    }
    let fail_count = um
        .get(kind)
        .and_then(|s| s.get("failCount"))
        .map(json_to_i64)
        .unwrap_or(0)
        + 1;
    let level = fail_count.clamp(0, BACKOFF_SECONDS.len() as i64 - 1);
    json!({"lastCheck": now, "failCount": fail_count, "failBackoff": level})
}


pub fn make_prompt(
    object_kind: &str,
    scenario: &str,
    title: &str,
    body: &str,
    options: Vec<Value>,
    extra: Option<Value>,
) -> Value {
    let base_kind = object_kind.rsplit('-').next().unwrap_or(object_kind);
    let priority = match (base_kind, scenario) {
        ("program", "missing") => 0,
        ("program", "outdated") => 2,
        ("model", "missing") => 1,
        ("model", "outdated") => 3,

        _ => 0,
    };
    let mut prompt = json!({
        "id": format!("{}-{}", object_kind, scenario),
        "object": object_kind,
        "scenario": scenario,
        "title": title,
        "body": body,
        "options": options,
        "priority": priority,
    });
    if let Some(Value::Object(map)) = extra {
        if let Some(target) = prompt.as_object_mut() {
            for (key, value) in map {
                target.insert(key.clone(), value.clone());
            }
        }
    }
    prompt
}


pub fn scenario_options(scenario: &str) -> Vec<Value> {
    if scenario == "missing" {
        return vec![
            json!({"action": "specify", "label": "指定位置"}),
            json!({"action": "download", "label": "直接下载", "primary": true}),
            json!({"action": "browser", "label": "自行下载"}),
        ];
    }
    vec![
        json!({"action": "download", "label": "下载更新", "primary": true}),
        json!({"action": "snooze", "label": "下次再说"}),
        json!({"action": "ignore", "label": "跳过这个版本"}),
    ]
}


pub fn make_program_prompt(
    status: &str,
    local: &str,
    remote: &str,
    size: u64,
    published: &str,
    url: &str,
    page: &str,
) -> Value {
    let title = if status == "missing" {
        "未找到程序"
    } else {
        "发现新版本 · 程序"
    };
    let version_text = if status == "outdated" {
        format!("当前 {} → 最新 {}", if local.is_empty() { "未安装" } else { local }, remote)
    } else {
        format!("最新版本 {}", remote)
    };
    let body = format!(
        "{}；大小约 {}；来源 GitHub；发布时间 {}。",
        version_text,
        human_bytes(size),
        if published.is_empty() { "未知" } else { published }
    );
    make_prompt(
        "program",
        status,
        title,
        &body,
        scenario_options(status),
        Some(json!({
            "remote": remote, "size": size, "url": url, "page": page, "source": "github",
        })),
    )
}


pub fn make_engine_program_prompt(
    engine: Engine,
    status: &str,
    local: &str,
    remote: &str,
    size: u64,
    published: &str,
    url: &str,
    page: &str,
) -> Value {
    let base = make_program_prompt(status, local, remote, size, published, url, page);
    let title = base.get("title").and_then(Value::as_str).unwrap_or("").to_string();
    let body = base.get("body").and_then(Value::as_str).unwrap_or("").to_string();
    make_prompt(
        &format!("{}-program", engine.key()),
        status,
        &title,
        &body,
        scenario_options(status),
        Some(json!({
            "remote": remote, "size": size, "url": url, "page": page,
            "source": "github", "engine": engine.key(),
        })),
    )
}


pub fn make_model_prompt(
    status: &str,
    local_rev: &str,
    revision: &str,
    estimate: u64,
    selected_count: usize,
    source: &str,
    page: &str,
) -> Value {
    let title = if status == "missing" {
        "未找到模型"
    } else {
        "发现新版本 · 模型"
    };
    let short_local: String = local_rev.chars().take(10).collect();
    let short_remote: String = revision.chars().take(10).collect();
    let version_text = if status == "outdated" {
        format!(
            "当前 {} → 最新 {}",
            if short_local.is_empty() { "未记录" } else { &short_local },
            short_remote
        )
    } else {
        format!("最新版本 {}", short_remote)
    };
    let source_label = if source == "modelscope" {
        "ModelScope 国内源"
    } else {
        "HuggingFace 国际源"
    };
    let body = format!(
        "{}；已勾选档位约 {}（{} 个文件）；来源 {}。",
        version_text,
        human_bytes(estimate),
        selected_count,
        source_label
    );
    make_prompt(
        "model",
        status,
        title,
        &body,
        scenario_options(status),
        Some(json!({
            "remote": revision, "size": estimate, "source": source,
            "url": page, "page": page,
        })),
    )
}


pub fn make_engine_model_prompt(
    engine: Engine,
    status: &str,
    local_rev: &str,
    revision: &str,
    estimate: u64,
    selected_count: usize,
    source: &str,
    page: &str,
) -> Value {
    let base = make_model_prompt(status, local_rev, revision, estimate, selected_count, source, page);
    let title = base.get("title").and_then(Value::as_str).unwrap_or("").to_string();
    let body = base.get("body").and_then(Value::as_str).unwrap_or("").to_string();
    make_prompt(
        &format!("{}-model", engine.key()),
        status,
        &title,
        &body,
        scenario_options(status),
        Some(json!({
            "remote": revision, "size": estimate, "source": source,
            "url": page, "page": page, "engine": engine.key(),
        })),
    )
}


pub fn source_fallback_prompt() -> Value {
    json!({
        "id": "source-fallback", "object": "source", "scenario": "fallback",
        "title": "国际源当前不可达", "priority": -1,
        "body": "HuggingFace 暂时无法连接，可切回国内源、重试或取消。",
        "options": [
            {"action": "switch_source", "label": "切回国内源", "primary": true},
            {"action": "retry_source", "label": "重试"},
            {"action": "cancel", "label": "取消"},
        ],
    })
}


pub fn resolve_action(
    prompt: &Value,
    action: &str,
    version: &str,
    now: f64,
) -> Value {
    let object_kind = prompt.get("object").and_then(Value::as_str).unwrap_or("");
    match action {
        "snooze" => {
            let section = if object_kind == "program" { "program" } else { "models" };
            json!({"next": "snoozed", "patch": {"section": section, "key": "snoozeUntil", "value": now + SNOOZE_SECONDS as f64}})
        }
        "ignore" => {
            if object_kind == "program" {
                json!({"next": "ignored", "patch": {"section": "program", "key": "ignoreVersions", "append": version}})
            } else {
                json!({"next": "ignored", "patch": {"section": "models", "key": "ignoreRevisions", "append": version}})
            }
        }
        "specify" => json!({"next": "location"}),
        "browser" => {
            let url = prompt.get("page").and_then(Value::as_str)
                .or_else(|| prompt.get("url").and_then(Value::as_str))
                .unwrap_or("");
            json!({"next": "browser", "url": url})
        }


        "download" | "downloadAll" => json!({"next": "download"}),
        "switch_source" => json!({"next": "switch_source"}),
        "retry_source" => json!({"next": "retry"}),
        "cancel" => json!({"next": "cancelled"}),
        _ => json!({"ok": false, "errors": [format!("未知操作：{}", action)]}),
    }
}


pub fn engine_state_project(
    um: &Value,
    engine: &str,
    engine_state: &Value,
    tasks: &[Value],
    checked_at: f64,
    offline: bool,
    checking: bool,
) -> Value {
    let key = engine_key(engine);
    let ecfg = um
        .get("engines")
        .and_then(|e| e.get(key))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let model_state = engine_state.get("models").cloned().unwrap_or_else(|| json!({}));
    let groups: Vec<&str> = match key {
        "image" => Engine::Image.spec().groups.to_vec(),
        _ => Engine::Video.spec().groups.to_vec(),
    };
    let emodels = ecfg.get("models");
    let selected: Vec<String> = emodels
        .and_then(|m| m.get("selectedGroups"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .filter(|g| groups.contains(g))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let group_sizes = model_state.get("groupSizes").cloned().unwrap_or_else(|| json!({}));


    let installed_now = model_state
        .get("installedGroups")
        .cloned()
        .unwrap_or_else(|| json!({}));


    let version_current = matches!(
        model_state.get("status").and_then(Value::as_str),
        Some("latest") | Some("local_newer") | Some("installed_local")
    );
    let estimate: u64 = selected
        .iter()
        .filter(|g| {
            !version_current
                || !installed_now.get(g.as_str()).and_then(Value::as_bool).unwrap_or(false)
        })
        .map(|g| group_sizes.get(g).map(json_to_u64).unwrap_or(0))
        .sum();
    let root_value = ecfg
        .get("modelRoot")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| match key {
            "image" => Engine::Image.spec().model_root.to_string(),
            _ => Engine::Video.spec().model_root.to_string(),
        });


    let legacy_models = um.get("models");
    let model_value = |name: &str, default: Value| -> Value {
        if let Some(found) = emodels.and_then(|m| m.get(name)) {
            return found.clone();
        }
        if key == "video" {
            if let Some(found) = legacy_models.and_then(|m| m.get(name)) {
                return found.clone();
            }
        }
        default
    };
    let edownload = ecfg.get("download");
    let legacy_download = um.get("download");
    let eprogram = ecfg.get("program");
    let legacy_program = um.get("program");
    let setting_value = |section: Option<&Value>, legacy: Option<&Value>, name: &str, default: Value| -> Value {
        if let Some(found) = section.and_then(|s| s.get(name)) {
            return found.clone();
        }
        if key == "video" {
            if let Some(found) = legacy.and_then(|s| s.get(name)) {
                return found.clone();
            }
        }
        default
    };

    let engine_tasks: Vec<&Value> = tasks
        .iter()
        .filter(|t| t.get("engine").and_then(Value::as_str) == Some(key))
        .collect();
    let prompts = engine_state.get("prompts").cloned().unwrap_or_else(|| json!([]));
    let prompt_count = prompts.as_array().map(Vec::len).unwrap_or(0);
    let active = engine_tasks
        .iter()
        .filter(|t| matches!(t.get("status").and_then(Value::as_str), Some("queued") | Some("active")))
        .count();

    let installed = emodels
        .and_then(|m| m.get("installedGroups"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let keep_old = setting_value(eprogram, legacy_program, "keepOldVersions", json!("all"));
    let keep_old_str = keep_old.as_str().filter(|s| !s.is_empty()).unwrap_or("all");
    let verify_sha256 = setting_value(edownload, legacy_download, "verifySha256", json!(true))
        .as_bool()
        .unwrap_or(true);

    json!({
        "ok": true,
        "engine": key,
        "program": engine_state.get("program").cloned().unwrap_or_else(|| json!({})),
        "models": model_state,
        "source": ecfg.get("source").and_then(Value::as_str)
            .or_else(|| um.get("source").and_then(Value::as_str))
            .unwrap_or("modelscope"),
        "groups": groups,
        "selectedGroups": selected,
        "installedGroups": installed,
        "groupSizes": group_sizes,
        "estimateBytes": estimate,
        "estimateLabel": human_bytes(estimate),
        "modelRoot": root_value,
        "workflows": model_value("workflows", json!([])),
        "videoRef": model_value("videoRef", json!(true)).as_bool().unwrap_or(true),
        "full": model_value("full", json!(false)).as_bool().unwrap_or(false),
        "settings": {
            "verifySha256": verify_sha256,
            "keepOldVersions": keep_old_str,

            "maxConcurrent": setting_value(edownload, legacy_download, "maxConcurrent", json!(2)),
        },
        "badge": {
            "prompt": prompt_count,
            "active": active,
            "hasUpdate": prompt_count > 0,
        },
        "lastCheck": checked_at,
        "offline": offline,
        "checking": checking,
        "tasks": engine_tasks,
    })
}


pub fn badge_of(prompts: &[Value], tasks: &[Value]) -> Value {
    let active = tasks
        .iter()
        .filter(|t| matches!(t.get("status").and_then(Value::as_str), Some("queued") | Some("active")))
        .count();
    json!({
        "prompt": prompts.len(),
        "active": active,
        "hasUpdate": !prompts.is_empty(),
    })
}


pub trait ToF64 {

    fn to_f64_value(self) -> f64;
}

impl ToF64 for f64 {
    fn to_f64_value(self) -> f64 { self }
}
impl ToF64 for u64 {
    fn to_f64_value(self) -> f64 { self as f64 }
}
impl ToF64 for i64 {
    fn to_f64_value(self) -> f64 { self as f64 }
}
impl ToF64 for usize {
    fn to_f64_value(self) -> f64 { self as f64 }
}


pub fn human_bytes(raw: impl ToF64) -> String {
    let mut value = raw.to_f64_value();
    if !value.is_finite() {
        value = 0.0;
    }
    for unit in ["B", "KB", "MB", "GB", "TB"] {
        if value.abs() < 1024.0 || unit == "TB" {
            return if unit == "B" {
                format!("{:.0} {}", value, unit)
            } else {
                format!("{:.2} {}", value, unit)
            };
        }
        value /= 1024.0;
    }
    "0 B".to_string()
}


fn json_to_i64(value: &Value) -> i64 {
    match value {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Value::String(s) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

fn json_to_f64(value: &Value) -> f64 {
    match value {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn json_to_u64(value: &Value) -> u64 {
    json_to_i64(value).max(0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_700_000_000.0;

    #[test]
    fn should_check_gates() {
        let um = json!({"autoCheck": true});
        assert!(should_check(&um, "program", false, NOW));

        let um = json!({"autoCheck": false});
        assert!(!should_check(&um, "program", false, NOW));
        assert!(should_check(&um, "program", true, NOW), "ignore_snooze 绕过 autoCheck");

        let um = json!({"program": {"snoozeUntil": NOW + 100.0}});
        assert!(!should_check(&um, "program", false, NOW));
        assert!(should_check(&um, "program", true, NOW));


        let um = json!({"program": {"failBackoff": 1, "lastCheck": NOW - 100.0}});
        assert!(!should_check(&um, "program", false, NOW));
        let um = json!({"program": {"failBackoff": 1, "lastCheck": NOW - 4000.0}});
        assert!(should_check(&um, "program", false, NOW));
    }

    #[test]
    fn record_result_backoff_progression() {
        let um = json!({"program": {"failCount": 0, "failBackoff": 0}});
        let fail1 = record_result_fields(&um, "program", false, NOW);
        assert_eq!(fail1["failCount"], 1);
        assert_eq!(fail1["failBackoff"], 1);
        assert_eq!(fail1["lastCheck"], json!(NOW));

        let um2 = json!({"program": {"failCount": 3, "failBackoff": 3}});
        let fail4 = record_result_fields(&um2, "program", false, NOW);
        assert_eq!(fail4["failCount"], 4);
        assert_eq!(fail4["failBackoff"], 3, "钳制到 BACKOFF_SECONDS 上限");

        let ok = record_result_fields(&um2, "program", true, NOW);
        assert_eq!(ok, json!({"lastCheck": NOW, "failBackoff": 0, "failCount": 0}));
    }

    #[test]
    fn prompt_priority_and_options_verbatim() {
        let p = make_prompt("program", "missing", "未找到程序", "body", scenario_options("missing"), None);
        assert_eq!(p["id"], "program-missing");
        assert_eq!(p["priority"], 0);
        assert_eq!(p["options"][0], json!({"action": "specify", "label": "指定位置"}));
        assert_eq!(p["options"][1], json!({"action": "download", "label": "直接下载", "primary": true}));

        let p = make_prompt("image-program", "outdated", "t", "b", scenario_options("outdated"), None);
        assert_eq!(p["id"], "image-program-outdated");
        assert_eq!(p["priority"], 2, "base_kind 取最后一段 program");

        let p = make_prompt("model", "outdated", "t", "b", scenario_options("outdated"), None);
        assert_eq!(p["priority"], 3);
        assert_eq!(p["options"][1], json!({"action": "snooze", "label": "下次再说"}));
        assert_eq!(p["options"][2], json!({"action": "ignore", "label": "跳过这个版本"}));

        let p = make_prompt("model", "missing", "t", "b", scenario_options("missing"), None);
        assert_eq!(p["priority"], 1);
    }

    #[test]
    fn prompt_text_matches_python_verbatim() {
        let p = make_program_prompt("outdated", "20261118", "20261127", 1_234_567, "2026-11-27T00:00:00Z", "https://url", "https://page");
        assert_eq!(p["title"], "发现新版本 · 程序");
        assert_eq!(p["body"], "当前 20261118 → 最新 20261127；大小约 1.18 MB；来源 GitHub；发布时间 2026-11-27T00:00:00Z。");
        assert_eq!(p["source"], "github");

        let p = make_program_prompt("missing", "", "20261127", 0, "", "", "");
        assert_eq!(p["title"], "未找到程序");
        assert_eq!(p["body"], "最新版本 20261127；大小约 0 B；来源 GitHub；发布时间 未知。");

        let p = make_model_prompt("outdated", "rev1234567890", "revabcdefghij", 2_097_152, 7, "modelscope", "https://ms");
        assert_eq!(p["title"], "发现新版本 · 模型");
        assert_eq!(p["body"], "当前 rev1234567 → 最新 revabcdefg；已勾选档位约 2.00 MB（7 个文件）；来源 ModelScope 国内源。");
    }

    #[test]
    fn p05_engine_prompt_object_routes_direct_download() {
        let program = make_engine_program_prompt(
            Engine::Image, "missing", "", "20261118", 5_414_650, "", "https://url", "https://page",
        );
        assert_eq!(program["object"], "image-program");
        assert_eq!(program["id"], "image-program-missing");
        assert_eq!(program["engine"], "image");
        assert_eq!(program["title"], "未找到程序");
        assert_eq!(program["options"][1]["action"], "download");

        let models = make_engine_model_prompt(
            Engine::Image, "missing", "", "rev123", 1024, 2, "modelscope", "https://page",
        );
        assert_eq!(models["object"], "image-model");
        assert_eq!(models["id"], "image-model-missing");
        assert_eq!(models["options"][1]["action"], "download");
    }

    #[test]
    fn source_fallback_prompt_verbatim() {
        let p = source_fallback_prompt();
        assert_eq!(p["id"], "source-fallback");
        assert_eq!(p["title"], "国际源当前不可达");
        assert_eq!(p["priority"], -1);
        assert_eq!(p["body"], "HuggingFace 暂时无法连接，可切回国内源、重试或取消。");
        assert_eq!(p["options"][0]["label"], "切回国内源");
    }

    #[test]
    fn resolve_action_snooze_ignore_semantics() {
        let prompt = json!({"object": "program"});
        let snooze = resolve_action(&prompt, "snooze", "20261127", NOW);
        assert_eq!(snooze["next"], "snoozed");
        assert_eq!(snooze["patch"]["section"], "program");
        assert_eq!(snooze["patch"]["key"], "snoozeUntil");
        assert_eq!(snooze["patch"]["value"], json!(NOW + 86400.0));

        let ignore = resolve_action(&prompt, "ignore", "20261127", NOW);
        assert_eq!(ignore["patch"]["key"], "ignoreVersions");
        assert_eq!(ignore["patch"]["append"], "20261127");

        let prompt = json!({"object": "image-model"});
        let ignore = resolve_action(&prompt, "ignore", "rev1", NOW);
        assert_eq!(ignore["patch"]["section"], "models");
        assert_eq!(ignore["patch"]["key"], "ignoreRevisions");

        assert_eq!(resolve_action(&prompt, "cancel", "", NOW)["next"], "cancelled");

        assert_eq!(resolve_action(&prompt, "download", "", NOW)["next"], "download");
        assert_eq!(resolve_action(&prompt, "downloadAll", "", NOW)["next"], "download");
        assert!(resolve_action(&prompt, "bogus", "", NOW)["ok"].as_bool() == Some(false));
    }

    #[test]
    fn engine_state_project_fields_and_video_fallback() {
        let um = json!({
            "source": "modelscope",
            "models": {"root": "models/h3", "videoRef": true, "full": false,
                       "workflows": ["t2va"], "installedGroups": {"t2va": false}},
            "program": {"keepOldVersions": "one"},
            "download": {"verifySha256": true},
            "engines": {
                "video": {"source": "huggingface", "modelRoot": "models/h3",
                          "models": {"selectedGroups": ["t2va"]}},
                "image": {"models": {"selectedGroups": [], "videoRef": false}}
            }
        });
        let engine_state = json!({
            "program": {"status": "latest"},
            "models": {"groupSizes": {"t2va": 1000}, "status": "outdated"},
            "prompts": [{"id": "program-outdated"}]
        });
        let tasks = json!([
            {"engine": "video", "status": "active"},
            {"engine": "image", "status": "queued"},
            {"engine": "video", "status": "done"}
        ]);
        let task_arr = tasks.as_array().unwrap();

        let video = engine_state_project(&um, "video", &engine_state, task_arr, NOW, false, false);
        for key in ["ok", "engine", "program", "models", "source", "groups", "selectedGroups",
                    "installedGroups", "groupSizes", "estimateBytes", "estimateLabel",
                    "modelRoot", "workflows", "videoRef", "full", "settings", "badge",
                    "lastCheck", "offline", "checking", "tasks"] {
            assert!(video.get(key).is_some(), "getEngineState 缺字段: {}", key);
        }
        assert_eq!(video["source"], "huggingface");
        assert_eq!(video["estimateBytes"], 1000);
        assert_eq!(video["settings"]["keepOldVersions"], "one", "VIDEO 兜底 legacy");
        assert_eq!(video["badge"]["prompt"], 1);
        assert_eq!(video["badge"]["active"], 1);
        assert_eq!(video["tasks"].as_array().unwrap().len(), 2);

        let image = engine_state_project(&um, "image", &engine_state, task_arr, NOW, true, true);
        assert_eq!(image["selectedGroups"], json!([]), "IMAGE 默认不选中");
        assert_eq!(image["groups"].as_array().unwrap().len(), 2);
        assert_eq!(image["settings"]["keepOldVersions"], "all", "IMAGE 不读 legacy");
        assert_eq!(image["settings"]["maxConcurrent"], 2);
        assert_eq!(video["settings"]["maxConcurrent"], 2);
        assert_eq!(image["badge"]["active"], 1);
        assert_eq!(image["offline"], true);
        assert_eq!(image["checking"], true);
        assert_eq!(image["modelRoot"], "models/h3image");
    }

    #[test]
    fn badge_and_human_bytes() {
        let prompts = json!([{"id": "a"}, {"id": "b"}]);
        let tasks = json!([
            {"status": "active"}, {"status": "queued"}, {"status": "done"}
        ]);
        let badge = badge_of(prompts.as_array().unwrap(), tasks.as_array().unwrap());
        assert_eq!(badge, json!({"prompt": 2, "active": 2, "hasUpdate": true}));


        assert_eq!(human_bytes(0_u64), "0 B");
        assert_eq!(human_bytes(1023_u64), "1023 B");
        assert_eq!(human_bytes(1024_u64), "1.00 KB");
        assert_eq!(human_bytes(1_234_567_u64), "1.18 MB");
        assert_eq!(human_bytes(2_097_152_u64), "2.00 MB");
        assert_eq!(human_bytes(-5_i64), "-5 B");
    }
}
