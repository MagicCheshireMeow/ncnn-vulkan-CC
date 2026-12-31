

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};


pub fn default_update_manager_value() -> Value {
    json!({
        "source": "modelscope",
        "autoCheck": true,
        "githubMirror": {"enabled": false, "url": "", "mode": "replace"},
        "windowTransparency": {"mode": "mica"},
        "download": {"maxRetries": 3, "progressThrottleMs": 150, "verifySha256": true,
                     "maxConcurrent": 2},
        "program": {
            "version": "", "cliDir": "", "manualVersion": "", "ignoreVersions": [],
            "snoozeUntil": 0, "lastCheck": 0, "failBackoff": 0, "failCount": 0,
            "keepOldVersions": "all"
        },
        "models": {
        "revision": "", "root": "models/h3", "workflows": ["t2va"],
        "videoRef": true, "full": false,
            "installedGroups": {
                "t2va": false, "fl2va": false, "ref2va": false, "video_ref": false,
            },
            "ignoreRevisions": [], "snoozeUntil": 0, "lastCheck": 0,
            "failBackoff": 0, "failCount": 0,
        },
        "engines": {
            "video": {
                "version": "", "cliDir": "", "modelRoot": "models/h3", "source": "modelscope",
                "program": {"manualVersion": "", "ignoreVersions": [], "snoozeUntil": 0,
                            "lastCheck": 0, "failBackoff": 0, "failCount": 0,
                            "keepOldVersions": "all"},
                "models": {"revision": "", "workflows": ["t2va"], "videoRef": true,
                           "full": false, "selectedGroups": ["t2va"],
                           "installedGroups": {"t2va": false, "fl2va": false,
                                               "ref2va": false, "video_ref": false},
                           "ignoreRevisions": [], "snoozeUntil": 0, "lastCheck": 0,
                           "failBackoff": 0, "failCount": 0},
            },
            "image": {
                "version": "", "cliDir": "", "modelRoot": "models/h3image", "source": "modelscope",
                "program": {"manualVersion": "", "ignoreVersions": [], "snoozeUntil": 0,
                            "lastCheck": 0, "failBackoff": 0, "failCount": 0,
                            "keepOldVersions": "all"},
                "models": {"revision": "", "selectedGroups": [],
                           "installedGroups": {"base": false, "online_conditioning": false},
                           "ignoreRevisions": [], "snoozeUntil": 0, "lastCheck": 0,
                           "failBackoff": 0, "failCount": 0},
            },
        },
        "downloads": {"queue": [], "maxRetries": 3},
        "cleanup": {"pendingFiles": []},
        "fileBrowser": {"lastDir": ""},
    })
}


fn sub_value<T>(path: &[&str]) -> T
where
    T: for<'de> Deserialize<'de>,
{
    let mut value = default_update_manager_value();
    for key in path {
        value = value
            .get_mut(key)
            .unwrap_or_else(|| panic!("默认表缺少路径 `{}`", key))
            .take();
    }
    serde_json::from_value(value).unwrap_or_else(|err| panic!("默认表与强类型结构不一致：{}", err))
}


pub fn deep_merge(base: &Value, overlay: &Value) -> Value {
    let mut result = match base {
        Value::Object(_) => base.clone(),
        _ => Value::Object(Map::new()),
    };
    let Some(overlay_map) = overlay.as_object() else {
        return result;
    };
    let result_map = result
        .as_object_mut()
        .expect("result 已确保为对象，此处必然成功");
    for (key, value) in overlay_map {
        let recurse = value.is_object()
            && result_map
                .get(key)
                .is_some_and(Value::is_object);
        if recurse {
            let merged = deep_merge(&result_map[key], value);
            result_map.insert(key.clone(), merged);
        } else {
            result_map.insert(key.clone(), value.clone());
        }
    }
    result
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateManager {
    pub source: String,
    #[serde(rename = "autoCheck")]
    pub auto_check: bool,
    #[serde(rename = "githubMirror")]
    pub github_mirror: GithubMirror,
    #[serde(rename = "windowTransparency")]
    pub window_transparency: WindowTransparency,
    pub download: DownloadSettings,

    pub program: LegacyProgram,

    pub models: LegacyModels,
    pub engines: Engines,
    pub downloads: DownloadsSettings,
    pub cleanup: CleanupSettings,
    #[serde(rename = "fileBrowser")]
    pub file_browser: FileBrowserSettings,

    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for UpdateManager {
    fn default() -> Self {
        sub_value(&[])
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GithubMirror {
    pub enabled: bool,
    pub url: String,
    pub mode: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for GithubMirror {
    fn default() -> Self {
        sub_value(&["githubMirror"])
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowTransparency {
    pub mode: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for WindowTransparency {
    fn default() -> Self {
        sub_value(&["windowTransparency"])
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadSettings {
    #[serde(rename = "maxRetries")]
    pub max_retries: i64,
    #[serde(rename = "progressThrottleMs")]
    pub progress_throttle_ms: i64,
    #[serde(rename = "verifySha256")]
    pub verify_sha256: bool,
    #[serde(rename = "maxConcurrent")]
    pub max_concurrent: i64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for DownloadSettings {
    fn default() -> Self {
        sub_value(&["download"])
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LegacyProgram {
    pub version: String,
    #[serde(rename = "cliDir")]
    pub cli_dir: String,
    #[serde(rename = "manualVersion")]
    pub manual_version: String,
    #[serde(rename = "ignoreVersions")]
    pub ignore_versions: Vec<String>,
    #[serde(rename = "snoozeUntil")]
    pub snooze_until: i64,
    #[serde(rename = "lastCheck")]
    pub last_check: i64,
    #[serde(rename = "failBackoff")]
    pub fail_backoff: i64,
    #[serde(rename = "failCount")]
    pub fail_count: i64,
    #[serde(rename = "keepOldVersions")]
    pub keep_old_versions: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for LegacyProgram {
    fn default() -> Self {
        sub_value(&["program"])
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LegacyModels {
    pub revision: String,
    pub root: String,
    pub workflows: Vec<String>,
    #[serde(rename = "videoRef")]
    pub video_ref: bool,
    pub full: bool,
    #[serde(rename = "installedGroups")]
    pub installed_groups: BTreeMap<String, bool>,
    #[serde(rename = "ignoreRevisions")]
    pub ignore_revisions: Vec<String>,
    #[serde(rename = "snoozeUntil")]
    pub snooze_until: i64,
    #[serde(rename = "lastCheck")]
    pub last_check: i64,
    #[serde(rename = "failBackoff")]
    pub fail_backoff: i64,
    #[serde(rename = "failCount")]
    pub fail_count: i64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for LegacyModels {
    fn default() -> Self {
        sub_value(&["models"])
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Engines {
    pub video: VideoEngine,
    pub image: ImageEngine,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Engines {
    fn default() -> Self {
        sub_value(&["engines"])
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoEngine {
    pub version: String,
    #[serde(rename = "cliDir")]
    pub cli_dir: String,
    #[serde(rename = "modelRoot")]
    pub model_root: String,
    pub source: String,
    pub program: EngineProgram,
    pub models: VideoModels,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for VideoEngine {
    fn default() -> Self {
        sub_value(&["engines", "video"])
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageEngine {
    pub version: String,
    #[serde(rename = "cliDir")]
    pub cli_dir: String,
    #[serde(rename = "modelRoot")]
    pub model_root: String,
    pub source: String,
    pub program: EngineProgram,
    pub models: GroupModels,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for ImageEngine {
    fn default() -> Self {
        sub_value(&["engines", "image"])
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineProgram {
    #[serde(rename = "manualVersion")]
    pub manual_version: String,
    #[serde(rename = "ignoreVersions")]
    pub ignore_versions: Vec<String>,
    #[serde(rename = "snoozeUntil")]
    pub snooze_until: i64,
    #[serde(rename = "lastCheck")]
    pub last_check: i64,
    #[serde(rename = "failBackoff")]
    pub fail_backoff: i64,
    #[serde(rename = "failCount")]
    pub fail_count: i64,
    #[serde(rename = "keepOldVersions")]
    pub keep_old_versions: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for EngineProgram {
    fn default() -> Self {
        sub_value(&["engines", "video", "program"])
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoModels {
    pub revision: String,
    pub workflows: Vec<String>,
    #[serde(rename = "videoRef")]
    pub video_ref: bool,
    pub full: bool,
    #[serde(rename = "selectedGroups")]
    pub selected_groups: Vec<String>,
    #[serde(rename = "installedGroups")]
    pub installed_groups: BTreeMap<String, bool>,
    #[serde(rename = "ignoreRevisions")]
    pub ignore_revisions: Vec<String>,
    #[serde(rename = "snoozeUntil")]
    pub snooze_until: i64,
    #[serde(rename = "lastCheck")]
    pub last_check: i64,
    #[serde(rename = "failBackoff")]
    pub fail_backoff: i64,
    #[serde(rename = "failCount")]
    pub fail_count: i64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for VideoModels {
    fn default() -> Self {
        sub_value(&["engines", "video", "models"])
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupModels {
    pub revision: String,
    #[serde(rename = "selectedGroups")]
    pub selected_groups: Vec<String>,
    #[serde(rename = "installedGroups")]
    pub installed_groups: BTreeMap<String, bool>,
    #[serde(rename = "ignoreRevisions")]
    pub ignore_revisions: Vec<String>,
    #[serde(rename = "snoozeUntil")]
    pub snooze_until: i64,
    #[serde(rename = "lastCheck")]
    pub last_check: i64,
    #[serde(rename = "failBackoff")]
    pub fail_backoff: i64,
    #[serde(rename = "failCount")]
    pub fail_count: i64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for GroupModels {
    fn default() -> Self {
        sub_value(&["engines", "image", "models"])
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadsSettings {
    pub queue: Vec<Value>,
    #[serde(rename = "maxRetries")]
    pub max_retries: i64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for DownloadsSettings {
    fn default() -> Self {
        sub_value(&["downloads"])
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupSettings {
    #[serde(rename = "pendingFiles")]
    pub pending_files: Vec<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for CleanupSettings {
    fn default() -> Self {
        sub_value(&["cleanup"])
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileBrowserSettings {
    #[serde(rename = "lastDir")]
    pub last_dir: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for FileBrowserSettings {
    fn default() -> Self {
        sub_value(&["fileBrowser"])
    }
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn strong_types_roundtrip_to_default_table() {
        let typed = serde_json::to_value(UpdateManager::default()).expect("默认表可序列化");
        assert_eq!(typed, default_update_manager_value());
    }


    #[test]
    fn default_table_key_fields_match_python() {
        let d = default_update_manager_value();
        assert_eq!(d["source"], "modelscope");
        assert_eq!(d["autoCheck"], true);
        assert_eq!(d["githubMirror"]["mode"], "replace");
        assert_eq!(d["windowTransparency"]["mode"], "mica");
        assert_eq!(d["download"]["maxConcurrent"], 2);
        assert_eq!(d["models"]["root"], "models/h3");
        assert_eq!(d["engines"]["video"]["modelRoot"], "models/h3");
        assert_eq!(d["engines"]["image"]["modelRoot"], "models/h3image");

        assert_eq!(d["engines"]["image"]["models"]["selectedGroups"], json!([]));

        assert_eq!(d["engines"]["video"]["models"]["selectedGroups"], json!(["t2va"]));
    }

    #[test]
    fn deep_merge_overrides_and_recurses() {
        let base = json!({"a": 1, "nest": {"x": 1, "y": 2}, "arr": [1, 2]});
        let overlay = json!({"b": 3, "nest": {"y": 9, "z": 7}, "arr": [9]});
        let merged = deep_merge(&base, &overlay);
        assert_eq!(merged, json!({
            "a": 1,
            "b": 3,
            "nest": {"x": 1, "y": 9, "z": 7},
            "arr": [9],
        }));

        assert_eq!(base["nest"]["y"], 2);
        assert_eq!(overlay["nest"]["y"], 9);
    }

    #[test]
    fn deep_merge_preserves_unknown_keys_and_handles_non_objects() {
        let base = json!({"known": 1, "unknown_legacy": {"keep": true}});
        let merged = deep_merge(&base, &json!({"new_key": "user value"}));
        assert_eq!(merged["unknown_legacy"]["keep"], true);
        assert_eq!(merged["new_key"], "user value");


        assert_eq!(deep_merge(&json!(42), &json!({"a": 1})), json!({"a": 1}));
        assert_eq!(deep_merge(&json!({"a": 1}), &json!("bad")), json!({"a": 1}));

        assert_eq!(
            deep_merge(&json!({"k": {"a": 1}}), &json!({"k": "scalar"})),
            json!({"k": "scalar"})
        );
    }

    #[test]
    fn flatten_extra_roundtrip_keeps_unknown_fields() {
        let raw = json!({
            "source": "modelscope", "autoCheck": true,
            "githubMirror": {"enabled": false, "url": "", "mode": "replace", "customHint": "keep"},
            "windowTransparency": {"mode": "mica"},
            "download": {"maxRetries": 3, "progressThrottleMs": 150, "verifySha256": true, "maxConcurrent": 2},
            "program": {"version": "", "cliDir": "", "manualVersion": "", "ignoreVersions": [],
                        "snoozeUntil": 0, "lastCheck": 0, "failBackoff": 0, "failCount": 0,
                        "keepOldVersions": "all"},
            "models": {"revision": "", "root": "models/h3", "workflows": ["t2va"],
                       "videoRef": true, "full": false,
                       "installedGroups": {"t2va": false, "fl2va": false, "ref2va": false, "video_ref": false},
                       "ignoreRevisions": [], "snoozeUntil": 0, "lastCheck": 0, "failBackoff": 0, "failCount": 0},
            "engines": {
                "video": {"version": "", "cliDir": "", "modelRoot": "models/h3", "source": "modelscope",
                          "program": {"manualVersion": "", "ignoreVersions": [], "snoozeUntil": 0,
                                      "lastCheck": 0, "failBackoff": 0, "failCount": 0, "keepOldVersions": "all"},
                          "models": {"revision": "", "workflows": ["t2va"], "videoRef": true, "full": false,
                                     "selectedGroups": ["t2va"],
                                     "installedGroups": {"t2va": false, "fl2va": false, "ref2va": false, "video_ref": false},
                                     "ignoreRevisions": [], "snoozeUntil": 0, "lastCheck": 0, "failBackoff": 0, "failCount": 0}},
                "image": {"version": "", "cliDir": "", "modelRoot": "models/h3image", "source": "modelscope",
                          "program": {"manualVersion": "", "ignoreVersions": [], "snoozeUntil": 0,
                                      "lastCheck": 0, "failBackoff": 0, "failCount": 0, "keepOldVersions": "all"},
                          "models": {"revision": "", "selectedGroups": [],
                                     "installedGroups": {"base": false, "online_conditioning": false},
                                     "ignoreRevisions": [], "snoozeUntil": 0, "lastCheck": 0, "failBackoff": 0, "failCount": 0}},
            },
            "downloads": {"queue": [], "maxRetries": 3},
            "cleanup": {"pendingFiles": []},
            "fileBrowser": {"lastDir": ""},
            "totallyUnknownTopLevel": {"nested": [1, 2, 3]},
        });
        let typed: UpdateManager = serde_json::from_value(raw.clone()).expect("可反序列化");
        let back = serde_json::to_value(typed).expect("可序列化");
        assert_eq!(back["totallyUnknownTopLevel"], raw["totallyUnknownTopLevel"]);
        assert_eq!(back["githubMirror"]["customHint"], "keep");
    }
}
