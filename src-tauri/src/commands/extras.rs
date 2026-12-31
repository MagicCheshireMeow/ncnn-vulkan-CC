

use std::path::{Path, PathBuf};

use serde_json::{json, Value};


fn resolve_output_path(raw: &str) -> PathBuf {
    let path = PathBuf::from(raw.trim());
    if path.is_relative() {
        crate::constants::app_dir().join(path)
    } else {
        path
    }
}


fn is_external_http_url(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

#[tauri::command(rename = "openOutput")]
pub fn open_output(path: String, reveal: Option<bool>) -> Value {
    let raw = path.trim();
    if raw.is_empty() {
        return json!({"ok": false, "errors": ["输出路径为空"]});
    }
    if is_external_http_url(raw) {
        return match tauri_plugin_opener::open_url(raw, None::<&str>) {
            Ok(()) => json!({"ok": true}),
            Err(error) => json!({"ok": false, "errors": [format!("打开链接失败：{}", error)]}),
        };
    }
    let resolved = resolve_output_path(raw);
    if !Path::new(&resolved).exists() {
        return json!({"ok": false, "errors": [format!("文件不存在：{}", resolved.to_string_lossy())]});
    }
    let result = if reveal.unwrap_or(false) {
        tauri_plugin_opener::reveal_item_in_dir(&resolved)
    } else {
        tauri_plugin_opener::open_path(&resolved, None::<&str>)
    };
    match result {
        Ok(()) => json!({"ok": true}),
        Err(error) => json!({"ok": false, "errors": [format!("打开失败：{}", error)]}),
    }
}


#[tauri::command(rename = "hwSnapshot")]
pub async fn hw_snapshot(device: Option<u32>) -> Value {
    let snap = crate::hardware::snapshot(device).await;
    serde_json::to_value(snap).unwrap_or_else(|error| {
        json!({"ok": false, "errors": [format!("硬件快照序列化失败：{}", error)]})
    })
}


fn scan_lora_root(root: &Path, current: &Path, depth: usize, out: &mut Vec<Value>) {
    if depth > 8 || out.len() >= 500 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(current) else { return };
    for entry in rd.flatten() {
        if out.len() >= 500 {
            break;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            scan_lora_root(root, &path, depth + 1, out);
        } else if ft.is_file() {
            let is_lora = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("safetensors"))
                .unwrap_or(false);
            if !is_lora {
                continue;
            }
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let folder = path
                .parent()
                .and_then(|p| p.strip_prefix(root).ok())
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            out.push(json!({
                "name": name,
                "path": path.to_string_lossy(),
                "folder": folder,
                "sizeBytes": size
            }));
        }
    }
}


#[tauri::command(rename = "scanLoras")]
pub fn scan_loras(models_dir: Option<String>) -> Value {
    let raw = models_dir.unwrap_or_default();
    let trimmed = raw.trim();
    let root = if trimmed.is_empty() {
        crate::constants::app_dir().join("models")
    } else {
        let p = PathBuf::from(trimmed);
        if p.is_relative() {
            crate::constants::app_dir().join(p)
        } else {
            p
        }
    };
    if !root.is_dir() {
        return json!({"ok": true, "root": root.to_string_lossy(), "files": []});
    }
    let mut files: Vec<Value> = Vec::new();
    scan_lora_root(&root, &root, 0, &mut files);
    files.sort_by(|a, b| {
        a["path"].as_str().unwrap_or("").to_lowercase().cmp(&b["path"].as_str().unwrap_or("").to_lowercase())
    });
    json!({"ok": true, "root": root.to_string_lossy(), "files": files})
}

fn err_json(message: impl Into<String>) -> Value {
    json!({"ok": false, "errors": [message.into()]})
}


fn image_mime(path: &Path) -> Option<&'static str> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}


fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}


#[tauri::command(rename = "readImageDataUrl")]
pub fn read_image_data_url(path: String) -> Value {
    let raw = path.trim();
    if raw.is_empty() {
        return err_json("图片路径为空");
    }
    let resolved = resolve_output_path(raw);
    let Some(mime) = image_mime(&resolved) else {
        return err_json("仅支持图片文件（png / jpg / jpeg / webp / bmp / gif）");
    };
    let meta = match std::fs::metadata(&resolved) {
        Ok(m) if m.is_file() => m,
        _ => return err_json(format!("图片不存在：{}", resolved.to_string_lossy())),
    };
    if meta.len() > 6 * 1024 * 1024 {
        return err_json("图片超过 6 MB，已跳过缩略图预览");
    }
    match std::fs::read(&resolved) {
        Ok(bytes) => json!({
            "ok": true,
            "dataUrl": format!("data:{};base64,{}", mime, base64_encode(&bytes)),
            "sizeBytes": bytes.len()
        }),
        Err(e) => err_json(format!("读取图片失败：{}", e)),
    }
}

#[tauri::command(rename = "skillList")]
pub fn skill_list() -> Value {
    let skills = crate::skills::list_skills();
    let dir = crate::skills::skills_dir();
    json!({"ok": true, "skills": skills, "dir": dir.to_string_lossy()})
}

#[tauri::command(rename = "skillCreate")]
pub fn skill_create(payload: Value) -> Value {
    let parsed: crate::skills::SkillCreatePayload = match serde_json::from_value(payload) {
        Ok(p) => p,
        Err(e) => return err_json(format!("技能参数无效：{}", e)),
    };
    match crate::skills::create_skill(parsed) {
        Ok(skill) => json!({"ok": true, "skill": skill}),
        Err(e) => err_json(e),
    }
}

#[tauri::command(rename = "skillDelete")]
pub fn skill_delete(id: String) -> Value {
    match crate::skills::delete_skill(&id) {
        Ok(()) => json!({"ok": true}),
        Err(e) => err_json(e),
    }
}

#[tauri::command(rename = "skillExport")]
pub fn skill_export(id: String, dest: String) -> Value {
    match crate::skills::export_skill(&id, &dest) {
        Ok(()) => json!({"ok": true, "dest": dest}),
        Err(e) => err_json(e),
    }
}

#[tauri::command(rename = "skillImportZip")]
pub fn skill_import_zip(path: String) -> Value {
    match crate::skills::import_zip(&path) {
        Ok(res) => json!({"ok": true, "imported": res.imported, "skipped": res.skipped}),
        Err(e) => err_json(e),
    }
}

#[tauri::command(rename = "skillImportFolder")]
pub fn skill_import_folder(path: String) -> Value {
    match crate::skills::import_folder(&path) {
        Ok(res) => json!({"ok": true, "imported": res.imported, "skipped": res.skipped}),
        Err(e) => err_json(e),
    }
}

#[tauri::command(rename = "skillImportFile")]
pub fn skill_import_file(path: String) -> Value {
    match crate::skills::import_file(&path) {
        Ok(skill) => {
            let id = skill.id.clone();
            json!({"ok": true, "skill": skill, "imported": [id], "skipped": []})
        }
        Err(e) => err_json(e),
    }
}

#[tauri::command(rename = "skillInstallUrl")]
pub async fn skill_install_url(url: String) -> Value {
    let result = tokio::task::spawn_blocking(move || crate::skills::install_from_url(&url)).await;
    match result {
        Ok(Ok(res)) => json!({"ok": true, "imported": res.imported, "skipped": res.skipped}),
        Ok(Err(e)) => err_json(e),
        Err(e) => err_json(format!("安装技能任务异常：{}", e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_output_rejects_empty_and_missing_paths() {
        assert_eq!(open_output("   ".to_string(), None)["ok"], false);
        let missing = open_output(
            "__definitely_missing_output_for_v380_test__.webm".to_string(),
            Some(true),
        );
        assert_eq!(missing["ok"], false);
    }

    #[test]
    fn external_http_url_helper_accepts_only_http_schemes() {
        assert!(is_external_http_url("https://github.com/MagicCheshireMeow/ncnn-vulkan-CC"));
        assert!(is_external_http_url("HTTP://cnb.cool/MagicCheshireMeow/ncnn-vulkan-CC"));
        assert!(!is_external_http_url("C:\\output\\file.webm"));
        assert!(!is_external_http_url("output.webm"));
        assert!(!is_external_http_url("file:///C:/output.webm"));
        assert!(!is_external_http_url("mailto:i@codev5.net"));
    }

    #[test]
    fn scan_loras_finds_nested_safetensors_and_ignores_others() {
        let root = std::env::temp_dir().join(format!("h3-scan-lora-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("h3")).unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        std::fs::write(root.join("h3").join("style.safetensors"), b"x").unwrap();
        std::fs::write(root.join("h3").join("readme.txt"), b"x").unwrap();
        std::fs::write(root.join(".hidden").join("secret.safetensors"), b"x").unwrap();
        let res = scan_loras(Some(root.to_string_lossy().to_string()));
        assert_eq!(res["ok"], true);
        let files = res["files"].as_array().unwrap();
        assert_eq!(files.len(), 1, "{:?}", files);
        assert_eq!(files[0]["name"], "style.safetensors");
        assert_eq!(files[0]["folder"], "h3");
        assert_eq!(files[0]["sizeBytes"], 1);
        assert!(files[0]["path"].as_str().unwrap().ends_with("style.safetensors"));
        let _ = std::fs::remove_dir_all(&root);

        let missing = scan_loras(Some(root.join("missing").to_string_lossy().to_string()));
        assert_eq!(missing["ok"], true);
        assert_eq!(missing["files"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn read_image_data_url_encodes_image_and_rejects_non_image() {
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(base64_encode(b"hi"), "aGk=");
        let root = std::env::temp_dir().join(format!("h3-img-data-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let png = root.join("a.png");
        std::fs::write(&png, [137u8, 80, 78, 71]).unwrap();
        let res = read_image_data_url(png.to_string_lossy().to_string());
        assert_eq!(res["ok"], true, "{:?}", res);
        assert_eq!(res["dataUrl"], "data:image/png;base64,iVBORw==");
        let txt = root.join("a.txt");
        std::fs::write(&txt, b"x").unwrap();
        assert_eq!(read_image_data_url(txt.to_string_lossy().to_string())["ok"], false);
        assert_eq!(read_image_data_url(root.join("missing.png").to_string_lossy().to_string())["ok"], false);
        assert_eq!(read_image_data_url("  ".to_string())["ok"], false);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn skill_delete_rejects_bad_id_and_missing_skill() {
        let missing = skill_delete("__no_such_skill_v310__".to_string());
        assert_eq!(missing["ok"], false);
        let bad = skill_delete("Bad ID!".to_string());
        assert_eq!(bad["ok"], false);
        let builtin = skill_delete("h3-t2va-cinematic".to_string());
        assert_eq!(builtin["ok"], false);
    }
}
