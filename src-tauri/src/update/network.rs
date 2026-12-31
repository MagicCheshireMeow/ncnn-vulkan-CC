

use std::time::Duration;

use serde_json::{json, Value};

use crate::engine::{engine_key, Engine};
use crate::net::client::{NetClient, NetConfig, NetError, ReqwestTransport};
use crate::update::checker::{
    human_bytes, make_engine_model_prompt, make_engine_program_prompt,
};
use crate::update::resolver::{ModelCatalog, VersionResolver};


const VIDEO_RELEASE_API: &str = "https://api.github.com/repos/nihui/h3-ncnn-vulkan/releases/latest";

const VIDEO_RELEASE_PAGE: &str = "https://github.com/nihui/h3-ncnn-vulkan/releases/tag/%s";

const MODELSCOPE_FILES_API: &str =
    "https://www.modelscope.cn/api/v1/models/{repo}/repo/files?Recursive=true";

const HUGGINGFACE_MODEL_API: &str = "https://huggingface.co/api/models/{repo}";

const HUGGINGFACE_TREE_API: &str = "https://huggingface.co/api/models/{repo}/tree/{rev}?recursive=true";


#[derive(Debug, Clone)]
pub struct CheckResult {

    pub ok: bool,

    pub engine: String,

    pub state: Value,

    pub errors: Vec<String>,

    pub offline: bool,
}


fn engine_of(s: &str) -> Engine {
    match engine_key(s) {
        "image" => Engine::Image,
        _ => Engine::Video,
    }
}


fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}


fn json_u64(value: Option<&Value>) -> u64 {
    match value {
        Some(Value::Number(n)) => n.as_u64().or_else(|| n.as_i64().map(|v| v.max(0) as u64)).unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse::<u64>().unwrap_or(0),
        _ => 0,
    }
}


fn json_str(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or("").to_string()
}


fn url_escape(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}


fn net_client(timeout_secs: u64) -> NetClient<ReqwestTransport> {
    NetClient::new(NetConfig {
        timeout: Duration::from_secs(timeout_secs),
        max_retries: 1,
    })
}


pub async fn fetch_program_latest(engine: Engine) -> Result<Value, NetError> {
    let spec = engine.spec();
    let api = if engine == Engine::Video {
        VIDEO_RELEASE_API
    } else {
        spec.release_api
    };
    let page_template = if engine == Engine::Video {
        VIDEO_RELEASE_PAGE
    } else {
        spec.release_page
    };
    let data = net_client(8).fetch_json(api).await?;
    if !data.is_object() {
        return Err(NetError::new("GitHub 返回格式不正确"));
    }
    let tag = json_str(data.get("tag_name"));
    let wanted = engine.zip_name(&tag);
    let assets = data.get("assets").and_then(Value::as_array).cloned().unwrap_or_default();
    let asset = assets
        .iter()
        .find(|item| json_str(item.get("name")) == wanted)
        .or_else(|| {
            assets.iter().find(|item| json_str(item.get("name")).ends_with("-windows.zip"))
        });
    let asset = asset.cloned().unwrap_or_else(|| json!({}));
    Ok(json!({
        "tag": tag,
        "published": json_str(data.get("published_at")),
        "page": page_template.replacen("%s", &tag, 1),
        "name": wanted,
        "size": json_u64(asset.get("size")),
        "url": json_str(asset.get("browser_download_url")),
        "digest": json_str(asset.get("digest")),
    }))
}


pub async fn fetch_model_manifest(source: &str, engine: Engine) -> Result<Value, NetError> {
    let spec = engine.spec();
    if source == "huggingface" {
        let meta_url = HUGGINGFACE_MODEL_API.replace("{repo}", spec.hf_repo);
        let meta = net_client(10).fetch_json(&meta_url).await?;
        let sha = json_str(meta.get("sha"));
        if sha.is_empty() {
            return Err(NetError::new("国际源未返回版本标识"));
        }
        let tree_url = HUGGINGFACE_TREE_API
            .replace("{repo}", spec.hf_repo)
            .replace("{rev}", &url_escape(&sha));
        let tree = net_client(10).fetch_json(&tree_url).await?;
        let raw = tree.as_array().cloned().unwrap_or_default();
        return Ok(json!({
            "revision": sha,
            "files": ModelCatalog::normalize(&raw, "huggingface", engine.key()),
        }));
    }
    let url = MODELSCOPE_FILES_API.replace("{repo}", spec.ms_repo);
    let data = net_client(10).fetch_json(&url).await?;
    let files_value = data
        .get("Data")
        .and_then(|d| d.get("Files"))
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| NetError::new("国内源返回格式不正确"))?;
    let files = ModelCatalog::normalize(&files_value, "modelscope", engine.key());
    Ok(json!({
        "revision": VersionResolver::dominant_revision(&files),
        "files": files,
    }))
}


pub(crate) fn program_exe_path(engine: Engine, configured_dir: &str) -> (String, bool) {
    let exe = crate::commands::build::resolve_exe(engine, Some(configured_dir));
    let exists = std::path::Path::new(&exe).is_file();
    (exe, exists)
}


pub(crate) fn program_local_version(
    effective_dir: &str,
    key: &str,
    cfg_version: &str,
    manual: &str,
) -> String {
    let is_tag = |text: &str| text.len() == 8 && text.bytes().all(|b| b.is_ascii_digit());
    let mut local = if is_tag(cfg_version) {
        cfg_version.to_string()
    } else {
        VersionResolver::parse_program_tag(effective_dir, key)
    };
    if (local.is_empty() || local == "unknown") && is_tag(manual) {
        local = manual.to_string();
    }
    local
}


pub(crate) fn is_installed_local(local: &str, exists: bool) -> bool {
    exists && (local.is_empty() || local == "unknown")
}


async fn check_program(engine: Engine, um: &Value, psec: &Value, ignore_snooze: bool) -> (Value, bool, Option<String>, Vec<Value>) {
    let key = engine.key();
    let spec = engine.spec();
    let ecfg = um.get("engines").and_then(|e| e.get(key)).cloned().unwrap_or_else(|| json!({}));
    let fallback = fetch_program_latest(engine).await;
    let (remote, ok, error) = match fallback {
        Ok(value) => (value, true, None),
        Err(err) => (json!({}), false, Some(err.message.clone())),
    };

    let configured_dir = json_str(ecfg.get("cliDir"));
    let configured_dir = if configured_dir.is_empty() && engine == Engine::Video {
        json_str(um.get("program").and_then(|p| p.get("cliDir")))
    } else {
        configured_dir
    };


    let (local_exe, exists) = program_exe_path(engine, &configured_dir);


    let effective_dir = std::path::Path::new(&local_exe)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let cfg_version = json_str(ecfg.get("version"));
    let cfg_version = if cfg_version.is_empty() && engine == Engine::Video {
        json_str(um.get("program").and_then(|p| p.get("version")))
    } else {
        cfg_version
    };
    let manual = json_str(psec.get("manualVersion"));
    let manual = if manual.is_empty() && engine == Engine::Video {
        json_str(um.get("program").and_then(|p| p.get("manualVersion")))
    } else {
        manual
    };
    let mut local = program_local_version(&effective_dir, key, &cfg_version, &manual);
    if !exists {
        local.clear();
    }
    let remote_tag = json_str(remote.get("tag"));
    let snooze = if ignore_snooze { 0.0 } else {
        psec.get("snoozeUntil").and_then(Value::as_f64).unwrap_or(0.0)
    };
    let ignored: Vec<String> = psec.get("ignoreVersions")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let mut resolver = VersionResolver::default();
    let mut status = resolver.classify_program(&local, &remote_tag, &ignored, snooze, now());
    if !exists && !remote_tag.is_empty() {
        status = "missing".to_string();
    }


    let installed_local = is_installed_local(&local, exists);
    if installed_local {
        status = "installed_local".to_string();
    }
    if !ok && !exists {
        status = "unknown".to_string();
    }
    let size = json_u64(remote.get("size"));
    let note = error.clone().unwrap_or_default();
    let program = json!({
        "status": status,
        "local": local,
        "remote": remote_tag,
        "published": json_str(remote.get("published")),
        "size": size,
        "sizeLabel": human_bytes(size),
        "url": json_str(remote.get("url")),
        "page": json_str(remote.get("page")),
        "name": json_str(remote.get("name")),
        "digest": json_str(remote.get("digest")),
        "exe": local_exe,
        "exeName": spec.exe,
        "exists": exists,
        "installedLocal": installed_local,
        "note": note,
    });

    let mut prompts = Vec::new();
    if ok && matches!(status.as_str(), "missing" | "outdated") {
        prompts.push(make_engine_program_prompt(
            engine,
            &status,
            &json_str(program.get("local")),
            &remote_tag,
            size,
            &json_str(program.get("published")),
            &json_str(program.get("url")),
            &json_str(program.get("page")),
        ));
    }
    (program, ok, error, prompts)
}


async fn check_models(
    engine: Engine,
    um: &Value,
    msec: &Value,
    source: &str,
    ignore_snooze: bool,
) -> (Value, bool, Option<String>, Vec<Value>, Option<String>) {
    let key = engine.key();
    let spec = engine.spec();
    let ecfg = um.get("engines").and_then(|e| e.get(key)).cloned().unwrap_or_else(|| json!({}));
    let fallback = fetch_model_manifest(source, engine).await;
    let (manifest, ok, error) = match fallback {
        Ok(value) => (value, true, None),
        Err(err) => (json!({"files": [], "revision": ""}), false, Some(err.message.clone())),
    };
    let files = manifest.get("files").and_then(Value::as_array).cloned().unwrap_or_default();
    let revision = json_str(manifest.get("revision"));
    let root_value = json_str(ecfg.get("modelRoot"));
    let root_value = if root_value.is_empty() { spec.model_root.to_string() } else { root_value };
    let root = std::path::Path::new(&root_value);
    let root = if root.is_absolute() {
        root.to_path_buf()
    } else {
        crate::constants::app_dir().join(root)
    };
    let groups: Vec<String> = spec.groups.iter().map(|g| g.to_string()).collect();
    let selected: Vec<String> = msec.get("selectedGroups")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .filter(|g| groups.iter().any(|x| x == g))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let workflows: Vec<String> = msec.get("workflows")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_else(|| vec!["t2va".to_string()]);
    let video_ref = msec.get("videoRef").and_then(Value::as_bool).unwrap_or(true);
    let full = msec.get("full").and_then(Value::as_bool).unwrap_or(false);
    let installed_map = ModelCatalog::install_status_engine(&root, key, &groups);
    let selection = if engine == Engine::Video {
        ModelCatalog::build_video(&files, &workflows, video_ref, full)
    } else {
        ModelCatalog::build_engine(&files, key, &selected)
    };


    let requested: Vec<String> = if engine == Engine::Video {
        ModelCatalog::active_groups(&workflows, video_ref, full)
    } else {
        selected.clone()
    };
    let pending: Vec<String> = requested
        .into_iter()
        .filter(|g| !installed_map.get(g).copied().unwrap_or(false))
        .collect();
    let pending_estimate = ModelCatalog::estimate_size(&ModelCatalog::build_engine(&files, key, &pending));
    let full_estimate = ModelCatalog::estimate_size(&selection);
    let installed = root.is_dir() && (installed_map.values().any(|v| *v) || revision.is_empty());
    let mut local_rev = json_str(msec.get("revision"));
    if local_rev.is_empty() && engine == Engine::Video {
        local_rev = json_str(um.get("models").and_then(|m| m.get("revision")));
    }
    let mut revision_to_persist = None;
    if root.is_dir() && local_rev.is_empty() && !revision.is_empty() && ok {
        revision_to_persist = Some(revision.clone());
        local_rev = revision.clone();
    }
    let snooze = if ignore_snooze { 0.0 } else {
        msec.get("snoozeUntil").and_then(Value::as_f64).unwrap_or(0.0)
    };
    let ignored: Vec<String> = msec.get("ignoreRevisions")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let mut resolver = VersionResolver::default();
    let mut status = resolver.classify_model(&local_rev, &revision, installed, &ignored, snooze, now());
    if !ok {
        status = "unknown".to_string();
    }

    let estimate = if matches!(status.as_str(), "latest" | "local_newer") {
        pending_estimate
    } else {
        full_estimate
    };
    let group_sizes = json!(groups.iter().map(|g| {
        (g.clone(), ModelCatalog::estimate_size(&ModelCatalog::build_engine(&files, key, &[g.clone()])))
    }).collect::<std::collections::BTreeMap<String, u64>>());
    let models = json!({
        "status": status,
        "local": local_rev,
        "remote": revision,
        "revision": revision,
        "installed": installed,
        "installedGroups": installed_map,
        "selectedGroups": selected,
        "fileCount": files.len(),
        "selectedCount": selection.len(),
        "pendingCount": pending.len(),
        "estimate": estimate,
        "estimateLabel": human_bytes(estimate),
        "files": files,
        "root": root.to_string_lossy().into_owned(),
        "groupSizes": group_sizes,
        "note": error.clone().unwrap_or_default(),
    });

    let mut prompts = Vec::new();
    if ok && matches!(status.as_str(), "missing" | "outdated") {
        let page = match source {
            "huggingface" => format!("https://huggingface.co/{}", spec.hf_repo),
            _ => format!("https://www.modelscope.cn/models/{}", spec.ms_repo),
        };
        prompts.push(make_engine_model_prompt(
            engine, &status, &local_rev, &revision, estimate, selection.len(), source, &page,
        ));
    }
    (models, ok, error, prompts, revision_to_persist)
}


pub async fn check_engine(engine: &str, um: &Value, ignore_snooze: bool) -> CheckResult {
    let e = engine_of(engine);
    let key = e.key().to_string();
    let ecfg = um.get("engines").and_then(|x| x.get(&key)).cloned().unwrap_or_else(|| json!({}));
    let psec = ecfg.get("program").cloned().unwrap_or_else(|| json!({}));
    let msec = ecfg.get("models").cloned().unwrap_or_else(|| json!({}));
    let source = json_str(ecfg.get("source"));
    let source = if source.is_empty() {
        json_str(um.get("source"))
    } else {
        source
    };
    let source = if source.is_empty() { "modelscope".to_string() } else { source };

    let (program, program_ok, program_error, mut prompts) =
        check_program(e, um, &psec, ignore_snooze).await;
    let (models, models_ok, models_error, model_prompts, revision_to_persist) =
        check_models(e, um, &msec, &source, ignore_snooze).await;
    prompts.extend(model_prompts);

    let mut errors = Vec::new();
    for error in [program_error, models_error].into_iter().flatten() {
        if !error.is_empty() && !errors.contains(&error) {
            errors.push(error);
        }
    }
    let offline = !program_ok && !models_ok;
    let note = if errors.is_empty() {
        String::new()
    } else {
        format!("检查未完成（离线）：{}", errors.join("；"))
    };
    let checked_at = now();
    let state = json!({
        "engine": key,
        "program": program,
        "models": models,
        "prompts": prompts,
        "source": source,
        "offline": offline,
        "checking": false,
        "checkedAt": checked_at,
        "note": note,
        "errors": errors,
        "revisionToPersist": revision_to_persist,
    });
    CheckResult {
        ok: program_ok || models_ok,
        engine: key,
        state,
        errors,
        offline,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_escape_keeps_unreserved() {
        assert_eq!(url_escape("abc123-._~"), "abc123-._~");
        assert_eq!(url_escape("a/b c"), "a%2Fb%20c");
    }

    #[test]
    fn program_fields_from_release_json() {
        let release = json!({
            "tag_name": "20261127",
            "published_at": "2026-11-27T00:00:00Z",
            "assets": [
                {"name": "h3-ncnn-vulkan-20261127-windows.zip", "size": 1234,
                 "browser_download_url": "https://github.com/x", "digest": "sha256:abc"}
            ]
        });
        let tag = json_str(release.get("tag_name"));
        assert_eq!(tag, "20261127");
        assert_eq!(json_u64(release["assets"][0].get("size")), 1234);
        assert_eq!(human_bytes(1234_u64), "1.21 KB");
    }


    #[test]
    #[ignore = "需要外网；手动取证用"]
    fn p0_real_network_check_reports_remote_version() {
        let um = json!({
            "source": "modelscope",
            "engines": {"video": {"source": "modelscope"}},
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("测试 runtime 构建失败");
        let result = runtime.block_on(check_engine("video", &um, true));
        assert!(result.ok, "检查失败：{:?}", result.errors);
        let remote = json_str(result.state["program"].get("remote"));
        println!(
            "[P0-DIAG] program={} errors={:?} note={}",
            result.state["program"],
            result.errors,
            json_str(result.state["program"].get("note"))
        );
        assert!(!remote.is_empty(), "program.remote 不应为空");
        assert!(remote.len() == 8 && remote.bytes().all(|b| b.is_ascii_digit()), "tag={}", remote);
        let projected = crate::update::checker::engine_state_project(
            &um, "video", &result.state, &[], 0.0, false, false,
        );
        assert_eq!(projected["program"]["remote"], json!(remote));
        println!("[P0-CHECK] engine=video remote={} errors={:?}", remote, result.errors);
    }

    #[test]
    fn offline_result_has_explicit_errors() {
        let result = CheckResult {
            ok: false,
            engine: "video".into(),
            state: json!({"note": "检查未完成（离线）：请求超时"}),
            errors: vec!["请求超时".into()],
            offline: true,
        };
        assert!(result.offline);
        assert!(!result.errors.is_empty());
        assert!(json_str(result.state.get("note")).contains("离线"));
    }


    #[test]
    fn v357_same_dir_exe_is_installed_local_for_all_engines() {
        for engine in [Engine::Video, Engine::Image] {
            let root = std::env::temp_dir().join(format!(
                "v357-samedir-{}-{}",
                engine.key(),
                std::process::id()
            ));
            let _ = std::fs::create_dir_all(&root);
            let exe = root.join(engine.spec().exe);
            std::fs::write(&exe, b"stub").expect("写入测试 exe 失败");

            let (path, exists) = program_exe_path(engine, &root.to_string_lossy());
            assert!(exists, "{} 同目录 exe 未被识别", engine.key());
            assert_eq!(path, exe.to_string_lossy());
            let local = crate::update::resolver::VersionResolver::parse_program_tag(
                &root.to_string_lossy(), engine.key(),
            );
            assert_eq!(local, "unknown", "无版本号的目录名应回退 installed_local");
            assert!(is_installed_local(&local, exists));
            let _ = std::fs::remove_dir_all(&root);
        }
    }


    #[test]
    fn v357_missing_exe_is_not_installed_local() {
        let (path, exists) = program_exe_path(
            Engine::Image,
            &std::env::temp_dir().join("v357-missing-dir").to_string_lossy(),
        );
        assert!(!exists, "空目录下不应识别到 exe：{}", path);
        assert!(!is_installed_local("unknown", exists));
        assert!(!is_installed_local("", false));
    }


    #[test]
    fn v358_program_local_version_tag_from_subdir_and_config_priority() {
        let subdir = r"C:\app\h3-ncnn-vulkan-20261127-windows";
        let image_subdir = r"C:\app\h3image-ncnn-vulkan-20261118-windows";

        assert_eq!(program_local_version(subdir, "video", "", ""), "20261127");
        assert_eq!(program_local_version(image_subdir, "image", "", ""), "20261118");

        assert_eq!(program_local_version(subdir, "video", "20260101", ""), "20260101");
        assert_eq!(program_local_version(image_subdir, "image", "20260102", ""), "20260102");

        assert_eq!(program_local_version(subdir, "video", "latest", ""), "20261127");
        assert_eq!(program_local_version(subdir, "video", "2026112", ""), "20261127");

        assert_eq!(program_local_version(subdir, "video", "", "20260101"), "20261127");
        assert_eq!(program_local_version(r"C:\app\plain", "video", "", "20260101"), "20260101");
        assert_eq!(program_local_version(r"C:\app\plain", "video", "", ""), "unknown");

        let tag = program_local_version(subdir, "video", "", "");
        assert!(!is_installed_local(&tag, true), "有版本 tag 应显示具体版本而非「已安装（本地）」");
        assert!(is_installed_local(&program_local_version(r"C:\app\plain", "video", "", ""), true));
    }
}
