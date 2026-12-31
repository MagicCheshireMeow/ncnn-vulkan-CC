

use std::path::Path;

use serde_json::Value;
use uuid::Uuid;

#[cfg(test)]
use crate::config::store::ConfigStore;
#[cfg(test)]
use serde_json::json;
use crate::download::state::safe_join;
use crate::download::{models_task, DownloadTask, FileItem, TaskKind};
use crate::engine::Engine;
use crate::update::checker::human_bytes;
use crate::update::resolver::ModelCatalog;
use crate::update::runtime::RuntimeChecker;


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramTarget {

    pub tag: String,

    pub url: String,

    pub size: u64,

    pub sha: Option<String>,

    pub name: String,
}


fn json_str(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or("").to_string()
}


fn json_u64(value: Option<&Value>) -> u64 {
    match value {
        Some(Value::Number(n)) => n
            .as_u64()
            .or_else(|| n.as_i64().map(|v| v.max(0) as u64))
            .unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse::<u64>().unwrap_or(0),
        _ => 0,
    }
}


fn valid_tag(tag: &str) -> bool {
    tag.len() == 8 && tag.bytes().all(|b| b.is_ascii_digit())
}


fn normalize_digest(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let without_algo = trimmed.strip_prefix("sha256:").unwrap_or(trimmed);
    let hex = without_algo.strip_prefix("0x").unwrap_or(without_algo);
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}


fn url_encode(segment: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        let safe = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~')
            || (keep_slash && byte == b'/');
        if safe {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}


pub fn resolve_program_tag(engine: Engine, um: &Value, version: &str) -> Option<String> {
    let key = engine.key();
    let persisted = RuntimeChecker::persisted_state(um, key);
    let ecfg = um.get("engines").and_then(|e| e.get(key));
    let candidates = [
        version.trim().to_string(),
        json_str(persisted.get("program").and_then(|p| p.get("remote"))),
        json_str(ecfg.and_then(|e| e.get("program")).and_then(|p| p.get("remote"))),
        json_str(um.get("program").and_then(|p| p.get("version"))),
    ];
    candidates.into_iter().find(|candidate| valid_tag(candidate))
}


pub fn resolve_program_target(
    engine: Engine,
    um: &Value,
    version: &str,
) -> Result<ProgramTarget, String> {
    let key = engine.key();
    let spec = engine.spec();
    let tag = resolve_program_tag(engine, um, version)
        .ok_or_else(|| "暂无可用的程序版本信息，请先检查更新".to_string())?;

    let persisted = RuntimeChecker::persisted_state(um, key);
    let snapshot_program = persisted.get("program");
    let ecfg = um.get("engines").and_then(|e| e.get(key));
    let mut url = json_str(snapshot_program.and_then(|p| p.get("url")));
    if url.is_empty() {
        url = json_str(ecfg.and_then(|e| e.get("program")).and_then(|p| p.get("url")));
    }
    if url.is_empty() {

        url = format!(
            "https://github.com/{}/releases/download/{}/{}",
            spec.release_repo(),
            tag,
            spec.zip.replace("{tag}", &tag)
        );
    }
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("程序下载地址无效，请先检查更新".to_string());
    }

    let size = json_u64(snapshot_program.and_then(|p| p.get("size")));
    let digest = json_str(snapshot_program.and_then(|p| p.get("digest")));
    Ok(ProgramTarget {
        tag: tag.clone(),
        url,
        size,
        sha: normalize_digest(&digest),
        name: spec.zip.replace("{tag}", &tag),
    })
}


pub fn build_program_task(
    engine: Engine,
    um: &Value,
    version: &str,
) -> Result<DownloadTask, String> {
    let target = resolve_program_target(engine, um, version)?;
    let file = FileItem {
        name: target.name.clone(),
        path: target.name.clone(),
        url: target.url.clone(),
        size: target.size,
        sha: target.sha.clone(),
        version: Some(target.tag.clone()),
    };
    let label = if engine == Engine::Video {
        format!("程序 {}", target.tag)
    } else {
        format!("{} · 程序 {}", engine.label(), target.tag)
    };
    Ok(DownloadTask::new(
        Uuid::new_v4(),
        engine,
        TaskKind::Program,
        label,
        target.tag,
        vec![file],
        Vec::new(),
        false,
        false,
    ))
}


pub fn model_file_url(
    engine: Engine,
    source: &str,
    revision: &str,
    path: &str,
    repo_path: &str,
) -> String {
    let spec = engine.spec();
    let full_path = if repo_path.is_empty() {
        format!("{}{}", spec.tree_prefix, path)
    } else {
        repo_path.to_string()
    };
    let quoted = url_encode(&full_path, true);
    let rev = url_encode(revision, false);
    if source == "huggingface" {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}?download=true",
            spec.hf_repo, rev, quoted
        )
    } else {
        format!(
            "https://www.modelscope.cn/api/v1/models/{}/repo?Revision={}&FilePath={}",
            spec.ms_repo, rev, quoted
        )
    }
}


pub fn resolve_model_revision(engine: Engine, um: &Value, version: &str) -> Option<String> {
    let explicit = version.trim();
    if !explicit.is_empty() {
        return Some(explicit.to_string());
    }
    let persisted = RuntimeChecker::persisted_state(um, engine.key());
    let models = persisted.get("models");
    let revision = json_str(models.and_then(|m| m.get("remote")));
    if !revision.is_empty() {
        return Some(revision);
    }
    let revision = json_str(models.and_then(|m| m.get("revision")));
    if !revision.is_empty() {
        return Some(revision);
    }
    if engine == Engine::Video {
        let legacy = json_str(um.get("models").and_then(|m| m.get("revision")));
        if !legacy.is_empty() {
            return Some(legacy);
        }
    }
    None
}


fn video_selection_config(um: &Value) -> (Vec<String>, bool, bool) {
    let msec = um.get("engines").and_then(|e| e.get("video")).and_then(|e| e.get("models"));
    let legacy = um.get("models");
    let pick = |name: &str| -> Option<Value> {
        msec.and_then(|m| m.get(name))
            .cloned()
            .or_else(|| legacy.and_then(|m| m.get(name)).cloned())
    };
    let workflows = match pick("workflows") {
        Some(Value::Array(arr)) => {
            let values: Vec<String> = arr
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();

            if values.is_empty() {
                vec!["t2va".to_string()]
            } else {
                values
            }
        }
        _ => vec!["t2va".to_string()],
    };
    let video_ref = pick("videoRef").and_then(|v| v.as_bool()).unwrap_or(true);
    let full = pick("full").and_then(|v| v.as_bool()).unwrap_or(false);
    (workflows, video_ref, full)
}


pub fn build_model_task(
    engine: Engine,
    um: &Value,
    version: &str,
    groups: Option<&[String]>,
) -> Result<DownloadTask, String> {
    let key = engine.key();
    let persisted = RuntimeChecker::persisted_state(um, key);
    let models = persisted.get("models");
    let files = models
        .and_then(|m| m.get("files"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if files.is_empty() {
        return Err("暂无可用的模型清单，请先检查更新".to_string());
    }
    let revision = resolve_model_revision(engine, um, version)
        .ok_or_else(|| "暂无可用的模型版本信息，请先检查更新".to_string())?;

    let ecfg = um.get("engines").and_then(|e| e.get(key));
    let msec = ecfg.and_then(|e| e.get("models"));
    let legal: Vec<String> = engine.spec().groups.iter().map(|g| g.to_string()).collect();

    let (workflows_for_task, video_ref, full, selection) = if engine == Engine::Video {
        let (workflows, video_ref, full) = video_selection_config(um);
        let selection = ModelCatalog::build_video(&files, &workflows, video_ref, full);
        (workflows, video_ref, full, selection)
    } else {


        let selected: Vec<String> = match groups {
            Some(list) => list
                .iter()
                .filter(|g| legal.contains(g))
                .cloned()
                .collect(),
            None => msec
                .and_then(|m| m.get("selectedGroups"))
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .filter(|g| legal.contains(&g.to_string()))
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        };
        if selected.is_empty() {
            return Err(format!("{} 模型下载必须显式选择至少一个合法档位", engine.label()));
        }
        let selection = ModelCatalog::build_engine(&files, key, &selected);


        (selected.clone(), false, false, selection)
    };
    if selection.is_empty() {
        return Err("当前勾选档位没有可下载的模型文件".to_string());
    }

    let source = json_str(ecfg.and_then(|e| e.get("source")));
    let source = if source.is_empty() {
        json_str(um.get("source"))
    } else {
        source
    };
    let source = if source.is_empty() {
        "modelscope".to_string()
    } else {
        source
    };

    let root = models_task::engine_model_root_under(&crate::constants::app_dir(), um, engine);
    let mut items: Vec<FileItem> = Vec::new();
    for item in &selection {
        let path = json_str(item.get("path"));
        if path.is_empty() {
            continue;
        }
        let final_path = safe_join(&root, &path)
            .map_err(|e| format!("模型文件路径不合法：{}", e))?;

        if final_path.is_file() && final_path.metadata().map(|m| m.len() > 0).unwrap_or(false) {
            continue;
        }
        let repo_path = json_str(item.get("repo_path"));
        let sha = normalize_digest(&json_str(item.get("sha")));
        let url = model_file_url(engine, &source, &revision, &path, &repo_path);
        items.push(FileItem {
            name: path.clone(),
            path,
            url,
            size: json_u64(item.get("size")),
            sha,
            version: Some(revision.clone()),
        });
    }
    if items.is_empty() {
        return Err("所选档位文件均已存在，无需重复下载".to_string());
    }

    let short_rev: String = revision.chars().take(8).collect();
    let label = if engine == Engine::Video {
        format!("模型 {}", short_rev)
    } else {
        format!("{} · 模型 {}", engine.label(), short_rev)
    };
    Ok(DownloadTask::new(
        Uuid::new_v4(),
        engine,
        TaskKind::Models,
        label,
        revision,
        items,
        workflows_for_task,
        video_ref,
        full,
    ))
}


pub fn precheck_disk(total: u64, model_root: &Path) -> Result<u64, String> {
    let need = ((total as f64) * 1.05) as u64;
    let app_free = crate::util::path::free_space(&crate::constants::app_dir());
    let model_free = crate::util::path::free_space(model_root);
    let free = app_free.min(model_free);
    if free == 0 {
        return Err(format!("无法读取磁盘空间：{}", model_root.display()));
    }
    if free < need {
        return Err(format!(
            "磁盘空间不足：需要约 {}，当前可用 {}",
            human_bytes(need),
            human_bytes(free)
        ));
    }
    Ok(free)
}


pub fn log_task(task: &DownloadTask, extra: &str) {
    let first_url = task.files.first().map(|f| f.url.as_str()).unwrap_or("");
    crate::diagnostics::log(format!(
        "update:enqueue task={} kind={} engine={} resolved_version={} size={} total={} files={} url={} {}",
        task.id,
        task.kind.as_str(),
        task.engine.key(),
        task.version,
        task.files.first().map(|f| f.size).unwrap_or(0),
        task.total,
        task.files.len(),
        first_url,
        extra
    ));
}


#[cfg(test)]
pub fn test_store() -> ConfigStore {
    let dir = std::env::temp_dir().join(format!("h3-task-builder-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("创建测试目录");
    ConfigStore::new(dir.join("config.json"))
}

#[cfg(test)]
mod tests {
    use super::*;


    fn checked_um() -> Value {
        json!({
            "source": "modelscope",
            "engines": {
                "video": {
                    "program": {"remote": "engines.video.program.remote"},
                    "models": {
                        "selectedGroups": ["t2va"],
                        "revision": "rev-video",
                        "workflows": ["t2va"],
                        "videoRef": true,
                        "full": false
                    },
                    "runtimeState": {
                        "program": {
                            "remote": "20261201",
                            "size": 13327163,
                            "url": "https://github.com/nihui/h3-ncnn-vulkan/releases/download/20261201/h3-ncnn-vulkan-20261201-windows.zip",
                            "digest": "sha256:abcdef"
                        },
                        "models": {
                            "remote": "rev-video",
                            "files": [{
                                "path": "vae/decoder.ncnn.bin",
                                "repo_path": "h3/vae/decoder.ncnn.bin",
                                "size": 4096,
                                "sha": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                            }]
                        }
                    }
                },
                "image": {
                    "models": {"selectedGroups": ["base"]},
                    "runtimeState": {
                        "program": {"remote": "20261201", "size": 222, "url": ""},
                        "models": {
                            "remote": "rev-image",
                            "files": [{
                                "path": "vae/decoder.ncnn.bin",
                                "repo_path": "h3image/vae/decoder.ncnn.bin",
                                "size": 8192,
                                "sha": ""
                            }]
                        }
                    }
                }
            },
            "models": {"workflows": ["t2va"], "videoRef": true, "full": false, "revision": "rev-video"}
        })
    }

    #[test]
    fn v3511_image_model_task_keeps_selected_groups_in_workflows() {
        let um = checked_um();
        let task = build_model_task(Engine::Image, &um, "", None)
            .expect("image model task should build from checked snapshot");
        assert_eq!(task.workflows, vec!["base".to_string()]);
    }

    #[test]
    fn p0_empty_version_resolves_real_tag_and_asset_size() {
        let um = checked_um();
        let target = resolve_program_target(Engine::Video, &um, "").unwrap();
        assert_eq!(target.tag, "20261201");
        assert_eq!(target.name, "h3-ncnn-vulkan-20261201-windows.zip");
        assert_eq!(target.size, 13327163);
        assert!(target.url.ends_with(
            "/releases/download/20261201/h3-ncnn-vulkan-20261201-windows.zip"
        ));
        assert!(!target.url.contains("/download//"));
        assert_eq!(target.sha, None, "非 64 位 digest 必须忽略而不是误判校验失败");
    }

    #[test]
    fn p0_program_task_is_program_kind_with_positive_total() {
        let task = build_program_task(Engine::Video, &checked_um(), "").unwrap();
        assert_eq!(task.kind, TaskKind::Program);
        assert_eq!(task.total, 13327163);
        assert_eq!(task.files.len(), 1);
        assert_eq!(task.version, "20261201");
        assert!(task.files[0].name.contains("20261201"));
        assert!(task.files[0].url.starts_with("https://github.com/nihui/h3-ncnn-vulkan/"));
    }

    #[test]
    fn p0_empty_snapshot_returns_error_instead_of_invalid_task() {
        let um = json!({});
        let err = build_program_task(Engine::Video, &um, "").unwrap_err();
        assert!(err.contains("请先检查更新"), "{}", err);
        let err = build_model_task(Engine::Video, &um, "", None).unwrap_err();
        assert!(err.contains("请先检查更新"), "{}", err);
    }

    #[test]
    fn p0_invalid_explicit_version_falls_back_to_snapshot() {
        let um = checked_um();
        assert_eq!(
            resolve_program_tag(Engine::Video, &um, "bad-tag"),
            Some("20261201".to_string())
        );
    }

    #[test]
    fn p0_image_program_repo_comes_from_spec() {
        let um = checked_um();
        let task = build_program_task(Engine::Image, &um, "").unwrap();
        assert_eq!(task.version, "20261201");
        assert_eq!(task.files[0].name, "h3image-ncnn-vulkan-20261201-windows.zip");
        assert!(task.files[0].url.contains(
            "github.com/nihui/h3image-ncnn-vulkan/releases/download/20261201/"
        ), "{}", task.files[0].url);
        assert_eq!(task.total, 222);
    }

    #[test]
    fn p0_model_task_is_models_kind_with_manifest_urls() {
        let um = checked_um();
        let task = build_model_task(Engine::Video, &um, "", None).unwrap();
        assert_eq!(task.kind, TaskKind::Models);
        assert_eq!(task.total, 4096);
        assert_eq!(task.files.len(), 1);
        assert!(task.files[0].url.contains("Revision=rev-video"));
        assert!(task.files[0].url.contains("FilePath=h3/vae/decoder.ncnn.bin"));
        assert_eq!(task.version, "rev-video");
        assert_eq!(task.workflows, vec!["t2va".to_string()]);
    }

    #[test]
    fn p0_engine_models_require_explicit_groups() {
        let um = checked_um();
        let err = build_model_task(Engine::Image, &um, "", Some(&[])).unwrap_err();
        assert!(err.contains("至少"), "{}", err);
        let task = build_model_task(
            Engine::Image,
            &um,
            "",
            Some(&["base".to_string()]),
        )
        .unwrap();
        assert_eq!(task.total, 8192);
        assert!(task.files[0].url.contains("h3image/vae/decoder.ncnn.bin"));
    }

    #[test]
    fn p0_model_urls_follow_engine_repo_and_source() {
        let url = model_file_url(
            Engine::Image,
            "huggingface",
            "abc123",
            "vae/decoder.ncnn.bin",
            "h3image/vae/decoder.ncnn.bin",
        );
        assert_eq!(
            url,
            "https://huggingface.co/nihui-szyl/h3-image-ncnn/resolve/abc123/h3image/vae/decoder.ncnn.bin?download=true"
        );
    }
}
