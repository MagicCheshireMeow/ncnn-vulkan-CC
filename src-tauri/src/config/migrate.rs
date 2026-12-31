

use serde_json::{json, Map, Value};

use crate::config::defaults::default_update_manager_value;
use crate::constants::{BACKDROP_DEFAULT, BACKDROP_MODES, VALID_MIRROR_MODES};
use crate::util::text;


fn set_field(object: &mut Value, key: &str, value: Value) {
    if let Some(map) = object.as_object_mut() {
        map.insert(key.to_string(), value);
    }
}


fn is_empty_like(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) => text.is_empty(),
        Some(Value::Array(items)) => items.is_empty(),

        Some(Value::Object(_)) => false,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|num| num == 0.0),

        Some(Value::Bool(flag)) => !*flag,
    }
}


fn truthy(value: Option<&Value>) -> bool {
    value.map_or(false, json_truthy)
}


fn json_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|num| num != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}


fn groups_active(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_object)
        .is_some_and(|groups| groups.values().any(json_truthy))
}


fn is_default_root(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) => text.is_empty() || text == "models/h3",
        _ => false,
    }
}


fn is_custom_root(value: Option<&Value>) -> bool {
    !is_default_root(value)
}


fn keep_is_non_default(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::String(text)) => !text.is_empty() && text != "all",
        _ => true,
    }
}


fn keep_is_all(value: Option<&Value>) -> bool {
    value.and_then(Value::as_str) == Some("all")
}


const PROGRAM_KEYS: [&str; 7] = [
    "manualVersion",
    "ignoreVersions",
    "snoozeUntil",
    "lastCheck",
    "failBackoff",
    "failCount",
    "keepOldVersions",
];


const MODEL_KEYS: [&str; 9] = [
    "workflows",
    "videoRef",
    "full",
    "installedGroups",
    "ignoreRevisions",
    "snoozeUntil",
    "lastCheck",
    "failBackoff",
    "failCount",
];


pub fn migrate_engines(um: &mut Value) {
    let Some(root) = um.as_object_mut() else {
        return;
    };


    let program_is_object = root.get("program").is_some_and(Value::is_object);
    let models_is_object = root.get("models").is_some_and(Value::is_object);
    let mut legacy_p = root
        .get("program")
        .filter(|value| value.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));
    let mut legacy_m = root
        .get("models")
        .filter(|value| value.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));


    if !root.get("engines").is_some_and(Value::is_object) {
        root.insert("engines".into(), json!({}));
    }
    {
        let engines = root
            .get_mut("engines")
            .and_then(Value::as_object_mut)
            .expect("engines 已确保为对象");
        if !engines.get("video").is_some_and(Value::is_object) {
            let default_video = default_update_manager_value()["engines"]["video"].clone();
            engines.insert("video".into(), default_video);
        }
    }
    let mut video = root
        .get_mut("engines")
        .and_then(Value::as_object_mut)
        .and_then(|engines| engines.remove("video"))
        .expect("video 已确保为对象");


    {
        let video_object = video.as_object_mut().expect("video 已确保为对象");
        if !video_object.get("program").is_some_and(Value::is_object) {
            video_object.insert("program".into(), json!({}));
        }
        if !video_object.get("models").is_some_and(Value::is_object) {
            video_object.insert("models".into(), json!({}));
        }
    }
    let mut vp = video.get("program").cloned().unwrap_or_else(|| json!({}));
    let mut vm = video.get("models").cloned().unwrap_or_else(|| json!({}));


    if !truthy(video.get("version")) && truthy(legacy_p.get("version")) {
        let value = legacy_p["version"].clone();
        set_field(&mut video, "version", value);
    }
    if !truthy(video.get("cliDir")) && truthy(legacy_p.get("cliDir")) {
        let value = legacy_p["cliDir"].clone();
        set_field(&mut video, "cliDir", value);
    }
    if !truthy(vm.get("revision")) && truthy(legacy_m.get("revision")) {
        let value = legacy_m["revision"].clone();
        set_field(&mut vm, "revision", value);
    }

    if video.get("modelRoot").and_then(Value::as_str) == Some("models/h3")
        && is_custom_root(legacy_m.get("root"))
    {
        let value = legacy_m["root"].clone();
        set_field(&mut video, "modelRoot", value);
    }
    for key in PROGRAM_KEYS {
        if is_empty_like(vp.get(key)) && !is_empty_like(legacy_p.get(key)) {
            let value = legacy_p[key].clone();
            set_field(&mut vp, key, value);
        }
    }
    for key in MODEL_KEYS {
        if is_empty_like(vm.get(key)) && !is_empty_like(legacy_m.get(key)) {
            let value = legacy_m[key].clone();
            set_field(&mut vm, key, value);
        }
    }


    if !truthy(legacy_p.get("version")) && truthy(video.get("version")) {
        let value = video["version"].clone();
        set_field(&mut legacy_p, "version", value);
    }
    if !truthy(legacy_p.get("cliDir")) && truthy(video.get("cliDir")) {
        let value = video["cliDir"].clone();
        set_field(&mut legacy_p, "cliDir", value);
    }
    if !truthy(legacy_m.get("revision")) && truthy(vm.get("revision")) {
        let value = vm["revision"].clone();
        set_field(&mut legacy_m, "revision", value);
    }
    if is_default_root(legacy_m.get("root")) && is_custom_root(video.get("modelRoot")) {
        let value = video["modelRoot"].clone();
        set_field(&mut legacy_m, "root", value);
    }
    for key in PROGRAM_KEYS {
        if is_empty_like(legacy_p.get(key)) && !is_empty_like(vp.get(key)) {
            let value = vp[key].clone();
            set_field(&mut legacy_p, key, value);
        }
    }
    for key in MODEL_KEYS {
        if is_empty_like(legacy_m.get(key)) && !is_empty_like(vm.get(key)) {
            let value = vm[key].clone();
            set_field(&mut legacy_m, key, value);
        }
    }


    for key in ["version", "cliDir"] {
        let video_value = video.get(key).filter(|value| truthy(Some(value))).cloned();
        let legacy_value = legacy_p.get(key).filter(|value| truthy(Some(value))).cloned();
        if let (Some(video_value), Some(legacy_value)) = (video_value, legacy_value) {
            if video_value != legacy_value {
                set_field(&mut legacy_p, key, video_value);
            }
        }
    }
    let video_revision = vm.get("revision").filter(|value| truthy(Some(value))).cloned();
    let legacy_revision = legacy_m
        .get("revision")
        .filter(|value| truthy(Some(value)))
        .cloned();
    if let (Some(video_revision), Some(legacy_revision)) = (video_revision, legacy_revision) {
        if video_revision != legacy_revision {
            set_field(&mut legacy_m, "revision", video_revision);
        }
    }
    if groups_active(vm.get("installedGroups"))
        && !groups_active(legacy_m.get("installedGroups"))
    {
        let value = vm["installedGroups"].clone();
        set_field(&mut legacy_m, "installedGroups", value);
    } else if groups_active(legacy_m.get("installedGroups"))
        && !groups_active(vm.get("installedGroups"))
    {
        let value = legacy_m["installedGroups"].clone();
        set_field(&mut vm, "installedGroups", value);
    }
    if keep_is_non_default(legacy_p.get("keepOldVersions"))
        && keep_is_all(vp.get("keepOldVersions"))
    {
        let value = legacy_p["keepOldVersions"].clone();
        set_field(&mut vp, "keepOldVersions", value);
    }
    if keep_is_non_default(vp.get("keepOldVersions"))
        && keep_is_all(legacy_p.get("keepOldVersions"))
    {
        let value = vp["keepOldVersions"].clone();
        set_field(&mut legacy_p, "keepOldVersions", value);
    }


    set_field(&mut video, "program", vp);
    set_field(&mut video, "models", vm);
    root.get_mut("engines")
        .and_then(Value::as_object_mut)
        .expect("engines 已确保为对象")
        .insert("video".into(), video);
    if program_is_object {
        root.insert("program".into(), legacy_p);
    }
    if models_is_object {
        root.insert("models".into(), legacy_m);
    }
}


pub fn validate_github_mirror_url(raw: &str) -> bool {
    if raw.trim().is_empty() || raw != raw.trim() {
        return false;
    }
    let chars: Vec<char> = raw.chars().collect();
    let mut index = 0usize;

    if !text::starts_with_ascii(&chars, index, "http") {
        return false;
    }
    index += 4;
    if index < chars.len() && chars[index] == 's' {
        index += 1;
    }
    if !text::starts_with_ascii(&chars, index, "://") {
        return false;
    }
    index += 3;

    let host_start = index;
    while index < chars.len() {
        let ch = chars[index];
        if ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' {
            index += 1;
        } else {
            break;
        }
    }
    if index == host_start {
        return false;
    }

    if index < chars.len() && chars[index] == ':' {
        index += 1;
        let port_start = index;
        while index < chars.len() && text::py_digit(chars[index]).is_some() {
            index += 1;
        }
        if index == port_start {
            return false;
        }
    }

    index + 1 == chars.len() && chars[index] == '/'
}


pub fn migrate_github_mirror(um: &mut Value) {
    let Some(root) = um.as_object_mut() else {
        return;
    };
    if !root.get("githubMirror").is_some_and(Value::is_object) {
        let defaults = default_update_manager_value();
        root.insert("githubMirror".into(), defaults["githubMirror"].clone());
        return;
    }
    let mirror = root
        .get_mut("githubMirror")
        .and_then(Value::as_object_mut)
        .expect("githubMirror 已确保为对象");


    if !mirror.contains_key("url") {
        mirror.insert("url".into(), Value::String(String::new()));
    }
    if !mirror.contains_key("mode") {
        mirror.insert("mode".into(), Value::String("replace".to_string()));
    }
    if !mirror.contains_key("enabled") {
        mirror.insert("enabled".into(), Value::Bool(false));
    }
    if !mirror["url"].is_string() {
        mirror.insert("url".into(), Value::String(String::new()));
    }
    let mode_ok = mirror["mode"]
        .as_str()
        .is_some_and(|mode| VALID_MIRROR_MODES.contains(&mode));
    if !mode_ok {
        mirror.insert("mode".into(), Value::String("replace".to_string()));
    }

    let enabled = json_truthy(&mirror["enabled"]);
    if enabled {
        let url = mirror["url"].as_str().unwrap_or("");
        if !validate_github_mirror_url(url) {

            mirror.insert("enabled".into(), Value::Bool(false));
            return;
        }
    }
    mirror.insert("enabled".into(), Value::Bool(enabled));
}


fn parse_int_like(value: Option<&Value>) -> Option<i64> {
    match value {
        None => Some(2),
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|number| number as i64)),
        Some(Value::String(text)) => text.trim().parse::<i64>().ok(),
        Some(Value::Bool(flag)) => Some(if *flag { 1 } else { 0 }),
        Some(Value::Null | Value::Array(_) | Value::Object(_)) => None,
    }
}


pub fn migrate_download_concurrency(um: &mut Value) {
    let Some(root) = um.as_object_mut() else {
        return;
    };
    if !root.get("download").is_some_and(Value::is_object) {
        let defaults = default_update_manager_value();
        root.insert("download".into(), defaults["download"].clone());
        return;
    }
    let download = root
        .get_mut("download")
        .and_then(Value::as_object_mut)
        .expect("download 已确保为对象");
    let value = parse_int_like(download.get("maxConcurrent")).unwrap_or(2);
    download.insert("maxConcurrent".into(), json!(value.clamp(1, 4)));
}


pub fn normalize_backdrop_mode(raw: &Value) -> String {
    if let Value::Bool(flag) = raw {
        return if *flag {
            BACKDROP_DEFAULT.to_string()
        } else {
            "off".to_string()
        };
    }
    let text = python_str(raw);
    let normalized = text.trim().to_lowercase();
    if BACKDROP_MODES.contains(&normalized.as_str()) {
        normalized
    } else {
        BACKDROP_DEFAULT.to_string()
    }
}


fn python_str(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Bool(flag) => {
            if *flag {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Value::Number(number) => {
            if number.as_f64().is_some_and(|num| num == 0.0) {
                String::new()
            } else {
                number.to_string()
            }
        }
        Value::Array(items) if items.is_empty() => String::new(),
        Value::Object(map) if map.is_empty() => String::new(),
        _ => serde_json::to_string(value).unwrap_or_default(),
    }
}


pub fn pre_convert_window_transparency(um: &mut Value) {
    let Some(root) = um.as_object_mut() else {
        return;
    };
    let Some(legacy) = root.get("windowTransparency").cloned() else {
        return;
    };
    match legacy {
        Value::Bool(enabled) => {
            let mode = if enabled { BACKDROP_DEFAULT } else { "off" };
            root.insert("windowTransparency".into(), json!({"mode": mode}));
        }
        Value::Object(mut state) => {
            if !state.contains_key("mode") {
                if let Some(Value::Bool(enabled)) = state.get("enabled") {
                    let mode = if *enabled { BACKDROP_DEFAULT } else { "off" };
                    state.insert("mode".into(), Value::String(mode.to_string()));
                    root.insert("windowTransparency".into(), Value::Object(state));
                }
            }
        }
        _ => {}
    }
}


pub fn migrate_window_transparency(um: &mut Value) {
    let Some(root) = um.as_object_mut() else {
        return;
    };
    let raw = root.get("windowTransparency").cloned();

    let mut legacy_enabled: Option<bool> = None;
    let mut explicit_mode: Option<Value> = None;
    let mut state: Map<String, Value> = Map::new();

    match raw {
        Some(Value::Bool(enabled)) => {
            legacy_enabled = Some(enabled);
        }
        Some(Value::Object(original)) => {
            state = original.clone();
            if let Some(Value::Bool(enabled)) = state.get("enabled") {
                legacy_enabled = Some(*enabled);
            }
            if let Some(mode) = state.get("mode") {
                explicit_mode = Some(mode.clone());
            }
        }
        _ => {}
    }

    let chosen = if let Some(mode) = explicit_mode {
        normalize_backdrop_mode(&mode)
    } else if let Some(enabled) = legacy_enabled {
        normalize_backdrop_mode(&Value::Bool(enabled))
    } else {
        normalize_backdrop_mode(
            state
                .get("mode")
                .unwrap_or(&Value::String(BACKDROP_DEFAULT.to_string())),
        )
    };
    state.insert("mode".into(), Value::String(chosen));
    state.remove("enabled");
    root.insert("windowTransparency".into(), Value::Object(state));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_url_validation_matches_python() {
        assert!(validate_github_mirror_url("https://gh.linkease.net/"));
        assert!(validate_github_mirror_url("http://localhost:5443/"));
        assert!(validate_github_mirror_url("https://mirror.example.com:8080/"));
        for bad in [
            "",
            "  ",
            "https://gh.linkease.net",
            "https://gh.linkease.net/path/",
            "https://gh.linkease.net/?q=1",
            "https://gh linkease.net/",
            " https://gh.linkease.net/",
            "https://gh.linkease.net/ ",
            "ftp://gh.linkease.net/",
            "https://gh.linkease.net//",
        ] {
            assert!(!validate_github_mirror_url(bad), "{:?} 必须是非法镜像 URL", bad);
        }
    }


    #[test]
    fn v359_mirror_url_matches_python_fullmatch() {
        let cases: &[(&str, bool)] = &[
            ("http://a/", true),
            ("https://gh.linkease.net:5443/", true),
            ("https://a.b-c.d/", true),
            ("http://127.0.0.1:8080/", true),
            ("https://a:٩/", true),
            ("https://a:0/", true),
            ("HTTPS://a/", false),
            ("https://a", false),
            ("https://a//", false),
            ("https://a/path/", false),
            ("https://a/?q=1", false),
            ("https://a/#f", false),
            (" https://a/", false),
            ("https://a/ ", false),
            ("https://:80/", false),
            ("https://a:/", false),
            ("https://a/٩", false),
            ("https://a b/", false),
            ("https://a@b/", false),
            ("ftp://a/", false),
        ];
        for (input, expected) in cases {
            assert_eq!(
                validate_github_mirror_url(input), *expected,
                "Python 差分不一致: {:?}", input
            );
        }
    }

    #[test]
    fn transparency_normalization_is_idempotent() {
        assert_eq!(normalize_backdrop_mode(&Value::Bool(true)), "mica");
        assert_eq!(normalize_backdrop_mode(&Value::Bool(false)), "off");
        assert_eq!(normalize_backdrop_mode(&json!("ACRYLIC")), "acrylic");
        assert_eq!(normalize_backdrop_mode(&json!("  off  ")), "off");
        assert_eq!(normalize_backdrop_mode(&json!("bogus")), "mica");
    }

    #[test]
    fn concurrency_clamp_is_idempotent() {
        let mut um = json!({"download": {"maxConcurrent": 99}});
        migrate_download_concurrency(&mut um);
        assert_eq!(um["download"]["maxConcurrent"], 4);
        migrate_download_concurrency(&mut um);
        assert_eq!(um["download"]["maxConcurrent"], 4);

        let mut um = json!({"download": {"maxConcurrent": "3"}});
        migrate_download_concurrency(&mut um);
        assert_eq!(um["download"]["maxConcurrent"], 3);

        let mut um = json!({"download": {"maxConcurrent": "bad"}});
        migrate_download_concurrency(&mut um);
        assert_eq!(um["download"]["maxConcurrent"], 2);
    }

    #[test]
    fn legacy_false_enabled_survives_merge_with_pre_convert() {

        let mut raw = json!({"updateManager": {"windowTransparency": {"enabled": false}}});
        pre_convert_window_transparency(&mut raw["updateManager"]);
        assert_eq!(raw["updateManager"]["windowTransparency"]["mode"], "off");
        let defaults = default_update_manager_value();
        let merged = crate::config::deep_merge(&defaults, &raw["updateManager"]);
        assert_eq!(merged["windowTransparency"]["mode"], "off");
    }
}
