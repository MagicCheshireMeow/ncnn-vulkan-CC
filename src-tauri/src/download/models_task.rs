

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::config::store::ConfigStore;
use crate::engine::Engine;

use super::state::{safe_join, FileItem};


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPlan {
    pub downloads: Vec<(FileItem, PathBuf)>,
    pub skipped: usize,
}


pub fn plan_model_downloads(
    files: &[FileItem],
    engine_root: &Path,
    tree_prefix: &str,
) -> Result<ModelPlan, String> {
    let mut downloads = Vec::new();
    let mut skipped = 0usize;
    for file in files {

        let prefix = tree_prefix.trim_end_matches('/');
        let has_prefix = !prefix.is_empty()
            && (file.path == prefix
                || file.path.starts_with(&format!("{}/", prefix)));
        let relative = if has_prefix {
            file.path.clone()
        } else {
            format!("{}/{}", prefix, file.path)
        };
        let final_path = safe_join(engine_root, &relative)?;
        if let Ok(meta) = std::fs::metadata(&final_path) {
            if meta.is_file() && meta.len() > 0 {
                skipped += 1;
                continue;
            }
        }
        downloads.push((file.clone(), final_path));
    }
    Ok(ModelPlan { downloads, skipped })
}


pub fn installed_groups(
    defaults: &Value,
    completed_groups: &[String],
) -> Value {
    let mut result = defaults
        .as_object()
        .cloned()
        .unwrap_or_default();
    for group in completed_groups {
        result.insert(group.clone(), Value::Bool(true));
    }
    Value::Object(result)
}


pub fn commit_model_config(
    store: &ConfigStore,
    engine: Engine,
    revision: &str,
    groups: &Value,
) -> Value {
    let key = engine.key();
    let mut patch = json!({
        "engines": {
            key: {
                "models": {
                    "revision": revision,
                    "installedGroups": groups,
                }
            }
        }
    });
    if engine == Engine::Video {
        patch["models"] = json!({
            "revision": revision,
            "installedGroups": groups,
        });
    }
    store.save(&patch)
}


pub fn default_groups(engine: Engine) -> Value {
    match engine {
        Engine::Video => json!({"t2va": false, "fl2va": false, "ref2va": false}),
        Engine::Image => json!({"base": false, "online_conditioning": false}),
    }
}


pub const SKIP_EXISTING_TOAST: &str = "已存在文件，跳过下载（未删除）";


pub fn engine_model_root(config: &Value, engine: Engine) -> PathBuf {
    engine_model_root_under(Path::new("."), config, engine)
}


pub fn engine_model_root_under(base: &Path, config: &Value, engine: Engine) -> PathBuf {


    let um = config.get("updateManager").unwrap_or(config);
    let key = engine.key();
    let candidate = um
        .get("engines")
        .and_then(|e| e.get(key))
        .and_then(|e| e.get("modelRoot"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let rel = match candidate {
        Some(s) => s.to_string(),
        None if engine == Engine::Video => {
            let legacy = um
                .get("models")
                .and_then(|m| m.get("root"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(Engine::Video.spec().model_root);
            legacy.to_string()
        }
        None => crate::engine::spec_for_key(key).model_root.to_string(),
    };
    let root = PathBuf::from(&rel);
    if root.is_absolute() {
        root
    } else {
        base.join(root)
    }
}


pub fn groups_for_engine(engine: Engine) -> Vec<String> {
    match engine {
        Engine::Video => vec!["t2va".into(), "fl2va".into(), "ref2va".into()],
        Engine::Image => vec!["base".into(), "online_conditioning".into()],
    }
}


pub fn selected_files(
    files: &[FileItem],
    selected_groups: &[String],
) -> Vec<FileItem> {
    if selected_groups.is_empty() {
        return Vec::new();
    }
    files
        .iter()
        .filter(|f| {
            f.version.as_deref()
                .map(|v| selected_groups.iter().any(|g| g == v))
                .unwrap_or(false)
        })
        .cloned()
        .collect()
}


pub fn groups_to_map(value: &Value) -> HashMap<String, bool> {
    value
        .as_object()
        .map(|m| m.iter().filter_map(|(k, v)| v.as_bool().map(|b| (k.clone(), b))).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, group: &str) -> FileItem {
        FileItem {
            name: path.to_string(), path: path.to_string(), url: "http://x".into(),
            size: 10, sha: None, version: Some(group.into()),
        }
    }

    #[test]
    fn d_skip_nonzero_existing_file() {
        let dir = std::env::temp_dir().join(format!("h3-models-{}", uuid::Uuid::new_v4()));
        let root = dir.join("models/h3");
        let prefix = "vae";
        let rel = format!("{}/existing.ncnn", prefix);
        let path = root.join(&rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"existing-user-data").unwrap();

        let files = vec![file("vae/existing.ncnn", "t2va"), file("vae/new.ncnn", "t2va")];
        let plan = plan_model_downloads(&files, &root, prefix).unwrap();
        assert_eq!(plan.skipped, 1);
        assert_eq!(plan.downloads.len(), 1);
        assert_eq!(plan.downloads[0].1, root.join("vae/new.ncnn"));

        assert_eq!(std::fs::read(&path).unwrap(), b"existing-user-data");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn d_zero_byte_file_is_not_skipped() {
        let dir = std::env::temp_dir().join(format!("h3-models-{}", uuid::Uuid::new_v4()));
        let root = dir.join("models");
        let path = root.join("vae/zero.ncnn");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"").unwrap();
        let files = vec![file("vae/zero.ncnn", "t2va")];
        let plan = plan_model_downloads(&files, &root, "vae").unwrap();
        assert_eq!(plan.skipped, 0);
        assert_eq!(plan.downloads.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn d_installed_groups_maps_completed() {
        let groups = installed_groups(&default_groups(Engine::Video), &["t2va".into()]);
        let map = groups_to_map(&groups);
        assert_eq!(map.get("t2va"), Some(&true));
        assert_eq!(map.get("fl2va"), Some(&false));
    }

    #[test]
    fn d_default_selection_is_empty_no_full_download() {
        let files = vec![file("vae/a.ncnn", "t2va"), file("vae/b.ncnn", "fl2va")];
        assert!(selected_files(&files, &[]).is_empty());
        assert_eq!(selected_files(&files, &["t2va".into()]).len(), 1);
    }

    #[test]
    fn d15_plan_rejects_traversal() {
        let files = vec![file("../evil", "t2va")];
        assert!(plan_model_downloads(&files, Path::new("C:/app"), "vae").is_err());
    }

    #[test]
    fn d_plan_prefix_requires_path_boundary() {
        let dir = std::env::temp_dir().join(format!("h3-models-{}", uuid::Uuid::new_v4()));
        let root = dir.join("models/h3");
        let files = vec![file("vae2/new.ncnn", "t2va"), file("vae/inside.ncnn", "t2va")];
        let plan = plan_model_downloads(&files, &root, "vae").unwrap();
        assert_eq!(plan.downloads.len(), 2);
        assert_eq!(plan.downloads[0].1, root.join("vae/vae2/new.ncnn"),
            "vae2 不等于 vae 前缀，必须补上前缀而非当成已有前缀");
        assert_eq!(plan.downloads[1].1, root.join("vae/inside.ncnn"));
    }

    #[test]
    fn d_engine_model_root_video_legacy_fallback() {
        let cfg = json!({"updateManager":{"models":{"root":"models/legacy"}}});
        assert_eq!(engine_model_root(&cfg, Engine::Video), PathBuf::from("./models/legacy"));
    }

    #[test]
    fn d_engine_model_root_under_uses_base_and_engine_override() {
        let cfg = json!({"updateManager":{
            "models":{"root":"models/legacy"},
            "engines":{"legacyUnknown":{"modelRoot":"D:/custom/unknown"}}
        }});
        let base = Path::new("C:/app");
        assert_eq!(
            engine_model_root_under(base, &cfg, Engine::Video),
            PathBuf::from("C:/app/models/legacy")
        );
        assert_eq!(
            engine_model_root_under(base, &cfg, Engine::Image),
            PathBuf::from("C:/app/models/h3image")
        );
    }

    #[test]
    fn v3511_engine_model_root_accepts_update_manager_subtree() {

        let um = json!({
            "models":{"root":"models/legacy"},
            "engines":{"legacyUnknown":{"modelRoot":"D:/custom/unknown"}}
        });
        let base = Path::new("C:/app");
        assert_eq!(
            engine_model_root_under(base, &um, Engine::Video),
            PathBuf::from("C:/app/models/legacy")
        );
        assert_eq!(
            engine_model_root_under(base, &um, Engine::Image),
            PathBuf::from("C:/app/models/h3image")
        );
    }
}
