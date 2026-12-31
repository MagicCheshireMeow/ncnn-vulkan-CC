

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

use serde_json::{json, Value};

use crate::config::store::ConfigStore;
use crate::update::checker::engine_state_project;
use crate::update::network::{check_engine, CheckResult};


#[derive(Debug, Default)]
pub struct RuntimeChecker {

    checking: AtomicBool,

    checked_at: RwLock<f64>,

    offline: AtomicBool,
}

impl RuntimeChecker {

    pub fn begin(&self) -> bool {
        self.checking.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }


    pub fn end(&self, checked_at: f64, offline: bool) {
        self.offline.store(offline, Ordering::SeqCst);
        if let Ok(mut guard) = self.checked_at.write() {
            *guard = checked_at;
        }
        self.checking.store(false, Ordering::SeqCst);
    }


    pub fn is_checking(&self) -> bool {
        self.checking.load(Ordering::SeqCst)
    }


    pub fn last_checked(&self) -> f64 {
        self.checked_at.read().map(|v| *v).unwrap_or(0.0)
    }


    pub fn is_offline(&self) -> bool {
        self.offline.load(Ordering::SeqCst)
    }


    pub async fn check(&self, engine: &str, um: &Value, store: &ConfigStore) -> CheckResult {
        let result = check_engine(engine, um, true).await;
        self.persist(&result, store);
        let checked_at = result.state.get("checkedAt").and_then(Value::as_f64).unwrap_or(0.0);
        self.end(checked_at, result.offline);
        result
    }


    fn persist(&self, result: &CheckResult, store: &ConfigStore) {
        let mut clean = result.state.clone();
        let revision = clean.get("revisionToPersist").and_then(Value::as_str).map(str::to_string);
        if let Some(obj) = clean.as_object_mut() {
            obj.remove("revisionToPersist");
        }
        let mut engine_patch = json!({"runtimeState": clean});
        if let Some(revision) = revision {
            engine_patch["models"] = json!({"revision": revision});
            if result.engine == "video" {

                let _ = store.save(&json!({"models": {"revision": revision}}));
            }
        }
        let saved = store.save(&json!({"engines": {result.engine.clone(): engine_patch}}));
        crate::diagnostics::log(format!(
            "update:check_persist engine={} ok={} offline={} saved={}",
            result.engine,
            result.ok,
            result.offline,
            saved.get("ok").and_then(Value::as_bool).unwrap_or(false)
        ));
    }


    pub fn persisted_state(um: &Value, engine: &str) -> Value {
        um.get("engines")
            .and_then(|e| e.get(engine))
            .and_then(|e| e.get("runtimeState"))
            .cloned()
            .unwrap_or_else(|| json!({}))
    }


    pub fn check_state_payload(&self, result: &CheckResult, all: bool) -> Value {
        let checked_at = result.state.get("checkedAt").and_then(Value::as_f64).unwrap_or_else(|| self.last_checked());
        let engines = if all {
            json!({ result.engine.clone(): result.state })
        } else {
            json!({ result.engine.clone(): result.state })
        };
        json!({
            "engines": engines,
            "checkedAt": checked_at,
            "checking": false,
            "offline": result.offline,
            "errors": result.errors,
            "note": result.state.get("note").cloned().unwrap_or_else(|| json!("")),
        })
    }


    pub fn all_state_payload(&self, checked_at: f64) -> Value {
        json!({
            "checkedAt": checked_at,
            "checking": false,
            "offline": self.is_offline(),
        })
    }


    pub fn all_prompts(um: &Value) -> Vec<Value> {
        let mut prompts = Vec::new();
        for key in ["video", "image"] {
            let state = Self::persisted_state(um, key);
            if let Some(list) = state.get("prompts").and_then(Value::as_array) {
                prompts.extend(list.iter().cloned());
            }
        }
        prompts
    }


    pub fn project(
        &self,
        engine: &str,
        um: &Value,
        installed: Value,
        tasks: &[Value],
    ) -> Value {
        let key = crate::engine::engine_key(engine);
        let persisted = Self::persisted_state(um, key);
        let program = persisted.get("program").cloned().unwrap_or_else(|| json!({}));
        let models_from_check = persisted.get("models").cloned().unwrap_or_else(|| json!({}));
        let mut models = installed.clone();
        if let (Some(target), Some(source)) = (models.as_object_mut(), models_from_check.as_object()) {
            for (field, value) in source {


                if field == "installedGroups" {
                    continue;
                }
                target.insert(field.clone(), value.clone());
            }
        }


        if let Some(obj) = models.as_object_mut() {
            let ecfg = um.get("engines").and_then(|e| e.get(key)).cloned().unwrap_or_else(|| json!({}));
            let mut local_rev = ecfg.get("models")
                .and_then(|m| m.get("revision"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if key == "video" && local_rev.is_empty() {
                local_rev = um.get("models")
                    .and_then(|m| m.get("revision"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
            }
            let remote_rev = models_from_check.get("remote")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let installed_any = installed
                .get("installedGroups")
                .and_then(Value::as_object)
                .map(|map| map.values().any(|v| v.as_bool() == Some(true)))
                .unwrap_or(false);
            let check_failed = models_from_check.get("status").and_then(Value::as_str) == Some("unknown");
            if !check_failed && !remote_rev.is_empty() {
                let ignored: Vec<String> = ecfg.get("models")
                    .and_then(|m| m.get("ignoreRevisions"))
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default();
                let snooze = ecfg.get("models")
                    .and_then(|m| m.get("snoozeUntil"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs_f64();
                let status = crate::update::resolver::VersionResolver::default().classify_model(
                    &local_rev, &remote_rev, installed_any, &ignored, snooze, now,
                );
                obj.insert("status".into(), json!(status));
                obj.insert("local".into(), json!(local_rev));
            }
        }
        let prompts = persisted.get("prompts").cloned().unwrap_or_else(|| json!([]));
        let engine_state = json!({
            "program": program,
            "models": models,
            "prompts": prompts,
        });
        let checked_at = {
            let persisted_at = persisted.get("checkedAt").and_then(Value::as_f64).unwrap_or(0.0);
            let runtime_at = self.last_checked();
            if runtime_at > persisted_at { runtime_at } else { persisted_at }
        };
        let offline = persisted.get("offline").and_then(Value::as_bool).unwrap_or(false)
            || self.is_offline();
        engine_state_project(
            um,
            key,
            &engine_state,
            tasks,
            checked_at,
            offline,
            self.is_checking(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_flags_and_payload_shape() {
        let checker = RuntimeChecker::default();
        assert!(!checker.is_checking());
        assert!(checker.begin());
        assert!(!checker.begin());
        checker.end(1_700_000_000.0, true);
        assert!(!checker.is_checking());
        assert!(checker.is_offline());
        assert_eq!(checker.last_checked(), 1_700_000_000.0);
        let result = CheckResult {
            ok: false,
            engine: "video".into(),
            state: json!({"checkedAt": 1_700_000_000.0, "note": "请求超时"}),
            errors: vec!["请求超时".into()],
            offline: true,
        };
        let payload = checker.check_state_payload(&result, false);
        assert!(payload["engines"]["video"].is_object());
        assert_eq!(payload["checking"], false);
        assert_eq!(payload["offline"], true);
        assert_eq!(payload["errors"][0], "请求超时");
    }


    #[test]
    fn p0_block_on_from_plain_thread_works() {
        let joined = std::thread::spawn(|| {
            assert!(tokio::runtime::Handle::try_current().is_err());
            let value = tauri::async_runtime::block_on(async { 42_u32 });
            assert_eq!(value, 42);
        })
        .join();
        assert!(joined.is_ok(), "block_on 入口 panic：{:?}", joined.err());
    }

    #[test]
    fn persistent_snapshot_fallback_is_empty() {
        let um = json!({"engines": {"video": {}}});
        assert_eq!(RuntimeChecker::persisted_state(&um, "video"), json!({}));
    }


    #[test]
    fn v357_project_refreshes_installed_state_and_model_status() {
        let um = json!({
            "engines": {"video": {
                "models": {
                    "revision": "20261127", "selectedGroups": ["t2va"],
                    "ignoreRevisions": [], "snoozeUntil": 0
                },
                "runtimeState": {
                    "checkedAt": 1_700_000_000.0,
                    "program": {"status": "outdated", "remote": "20261201"},
                    "models": {
                        "status": "outdated", "local": "20260101", "remote": "20261127",
                        "installedGroups": {"t2va": false},
                        "groupSizes": {"t2va": 1024, "fl2va": 2048},
                        "estimate": 1024
                    },
                    "prompts": []
                }
            }}
        });
        let checker = RuntimeChecker::default();
        let fresh = json!({"installedGroups": {"t2va": true, "fl2va": true}});
        let out = checker.project("video", &um, fresh, &[]);
        assert_eq!(out["models"]["installedGroups"]["t2va"], true,
                   "旧快照把已安装状态覆盖回未安装");
        assert_eq!(out["models"]["status"], "latest", "本地 revision 与远端一致应标最新");
        assert_eq!(out["models"]["local"], "20261127");
        assert_eq!(out["estimateBytes"], 0, "已安装档位不应计入待下载大小");
    }


    #[test]
    fn v357_project_keeps_unknown_when_remote_check_failed() {
        let um = json!({
            "engines": {"image": {
                "models": {"revision": "20261127", "selectedGroups": ["base"]},
                "runtimeState": {
                    "models": {
                        "status": "unknown", "local": "", "remote": "",
                        "installedGroups": {"base": false}, "groupSizes": {"base": 100}
                    },
                    "prompts": []
                }
            }}
        });
        let checker = RuntimeChecker::default();
        let out = checker.project("image", &um, json!({"installedGroups": {"base": true}}), &[]);
        assert_eq!(out["models"]["status"], "unknown", "离线检查失败被误标为最新");
    }


    #[test]
    fn v357_project_marks_outdated_when_local_revision_behind() {
        let um = json!({
            "engines": {"image": {
                "models": {"revision": "20260101", "selectedGroups": ["base"],
                           "ignoreRevisions": [], "snoozeUntil": 0},
                "runtimeState": {
                    "models": {
                        "status": "outdated", "local": "20260101", "remote": "20261127",
                        "installedGroups": {"base": false},
                        "groupSizes": {"base": 4096}
                    },
                    "prompts": []
                }
            }}
        });
        let checker = RuntimeChecker::default();
        let out = checker.project(
            "image", &um, json!({"installedGroups": {"base": true}}), &[],
        );
        assert_eq!(out["models"]["status"], "outdated");
        assert_eq!(out["estimateBytes"], 4096, "有新版本时下载大小不应归零");
    }
}
