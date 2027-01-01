

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tauri::WebviewWindow;

use crate::constants::{app_dir, config_path};
use crate::engine::Engine;
use crate::util::path::{expand_user, expand_vars, lexical_absolute, normalize_path};


const FILE_FILTERS: [(&str, &str); 7] = [
    ("image", "图片 (*.png;*.jpg;*.jpeg;*.webp)"),
    ("video", "视频 (*.webm;*.mkv)"),
    ("audio", "音频 (*.wav;*.webm;*.mkv)"),
    ("lora", "LoRA (*.safetensors)"),
    ("exe", "可执行文件 (*.exe)"),
    ("output", "视频 (*.webm;*.mkv)"),
    ("any", "所有文件 (*.*)"),
];


fn filter_label(filter_key: &str) -> &'static str {
    FILE_FILTERS
        .iter()
        .find(|(key, _)| *key == filter_key)
        .map(|(_, label)| *label)
        .unwrap_or("所有文件 (*.*)")
}


fn match_ext(name: &str, pattern: &str) -> bool {
    let body = if let (Some(start), Some(end)) = (pattern.find('('), pattern.rfind(')')) {
        if end > start {
            &pattern[start + 1..end]
        } else {
            pattern
        }
    } else {
        pattern
    };
    let extensions: Vec<&str> = body
        .split(';')
        .map(str::trim)
        .filter(|ext| !ext.is_empty() && *ext != "*.*")
        .collect();
    if extensions.is_empty() {
        return true;
    }
    let lowered = name.to_lowercase();
    extensions.iter().any(|ext| {
        let suffix = ext.trim_start_matches('*').to_lowercase();
        !suffix.is_empty() && lowered.ends_with(&suffix)
    })
}


fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}


fn file_entry(path: &Path, name: String, size: u64) -> Value {
    json!({"name": name, "path": path_string(path), "size": size})
}


fn dir_entry(path: &Path, name: String) -> Value {
    json!({"name": name, "path": path_string(path)})
}


pub fn list_dir(path: &str, filter_key: &str) -> Value {
    let raw = if path.is_empty() { "~" } else { path };
    let expanded = expand_user(&expand_vars(raw));
    let target = lexical_absolute(&PathBuf::from(expanded));
    if !target.is_dir() {
        return json!({
            "ok": false,
            "path": path_string(&target),
            "parent": path_string(&target),
            "dirs": [],
            "files": [],
            "error": "目录不存在或不可读",
        });
    }

    let pattern = filter_label(if filter_key.is_empty() { "any" } else { filter_key });
    let mut dirs: Vec<(String, Value)> = Vec::new();
    let mut files: Vec<(String, Value)> = Vec::new();
    let mut error = String::new();

    match fs::read_dir(&target) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                let entry_path = entry.path();

                let file_type = match entry.file_type() {
                    Ok(kind) => kind,
                    Err(_) => continue,
                };
                if file_type.is_dir() {
                    dirs.push((name.to_lowercase(), dir_entry(&entry_path, name)));
                } else if file_type.is_file() {
                    if match_ext(&name, pattern) {
                        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                        files.push((name.to_lowercase(), file_entry(&entry_path, name, size)));
                    }
                }
            }
        }
        Err(err) => {
            error = format!("无法读取目录：{}", err);
        }
    }

    dirs.sort_by(|a, b| a.0.cmp(&b.0));
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let parent = target.parent().unwrap_or(&target);
    let parent_str = if parent == target {
        path_string(&target)
    } else {
        path_string(parent)
    };

    json!({
        "ok": true,
        "path": path_string(&target),
        "parent": parent_str,
        "dirs": dirs.into_iter().map(|(_, value)| value).collect::<Vec<_>>(),
        "files": files.into_iter().map(|(_, value)| value).collect::<Vec<_>>(),
        "error": error,
    })
}


pub fn normalize_path_cmd(raw: &str) -> Value {
    let text = raw.trim();
    if text.is_empty() {
        return json!({
            "ok": true, "path": "", "exists": false, "isDir": false, "error": "请输入路径",
        });
    }
    let target = normalize_path(text);
    let target_str = path_string(&target);
    let exists = target.exists();
    let is_dir = exists && target.is_dir();
    json!({
        "ok": true,
        "path": target_str,
        "exists": exists,
        "isDir": is_dir,
        "error": if exists { String::new() } else { format!("路径不存在：{}", target_str) },
    })
}


pub fn browse_config(last_dir: &str) -> Value {
    let last = if last_dir.is_empty() || !Path::new(last_dir).is_dir() {
        path_string(&app_dir())
    } else {
        last_dir.to_string()
    };
    let filters: Vec<Value> = FILE_FILTERS
        .iter()
        .map(|(key, label)| {
            json!({"key": key, "label": label, "pattern": label})
        })
        .collect();
    let roots = json!([
        {"name": "程序目录", "path": path_string(&app_dir())},
        {"name": "用户目录", "path": home_display()},
    ]);
    json!({"ok": true, "lastDir": last, "filters": filters, "roots": roots})
}


fn home_display() -> String {
    crate::util::path::home_dir().unwrap_or_else(|| path_string(&app_dir()))
}


pub fn remember_dir_path(path: &str) -> Option<String> {
    if path.is_empty() {
        None
    } else {
        Some(path.to_string())
    }
}


pub fn get_cli_info(engine: Engine, exe: &str, cli_dir: &str) -> Value {
    let path = Path::new(exe);
    json!({
        "path": exe,
        "dir": cli_dir,
        "exists": path.is_file(),
        "configPath": path_string(&config_path()),
        "engine": engine.key(),
    })
}


pub fn validate_cli(path: &str, engine: Engine, cli_dir: &str) -> Value {
    if path.is_empty() {
        return json!({"ok": false, "errors": ["未选择文件"]});
    }
    if !Path::new(path).is_file() {
        return json!({"ok": false, "errors": ["所选路径不是有效文件"]});
    }
    let mut info = get_cli_info(engine, path, cli_dir);
    if let Some(obj) = info.as_object_mut() {
        obj.insert("ok".to_string(), Value::Bool(true));
    }
    info
}


fn rfd_filter(filter_key: &str) -> (&'static str, Vec<&'static str>) {
    let label = filter_label(filter_key);
    let body = if let (Some(start), Some(end)) = (label.find('('), label.rfind(')')) {
        &label[start + 1..end]
    } else {
        "*.*"
    };
    let extensions: Vec<&str> = body
        .split(';')
        .map(str::trim)
        .filter(|ext| !ext.is_empty() && *ext != "*" && *ext != "*.*")
        .map(|ext| ext.trim_start_matches('*').trim_start_matches('.'))
        .filter(|ext| !ext.is_empty())
        .collect();
    (label, extensions)
}


fn with_parent(dialog: rfd::FileDialog, parent: Option<&WebviewWindow>) -> rfd::FileDialog {
    match parent {
        Some(parent) => dialog.set_parent(parent),
        None => dialog,
    }
}

pub fn pick_files(filter_key: &str, multiple: bool, parent: Option<&WebviewWindow>) -> Value {
    let (name, extensions) = rfd_filter(filter_key);
    let mut dialog = rfd::FileDialog::new();
    if !extensions.is_empty() {
        dialog = dialog.add_filter(name, &extensions);
    }
    let dialog = with_parent(dialog, parent);
    let paths: Vec<String> = if multiple {
        dialog
            .pick_files()
            .unwrap_or_default()
            .iter()
            .map(|p| path_string(p))
            .collect()
    } else {
        dialog
            .pick_file()
            .map(|p| vec![path_string(&p)])
            .unwrap_or_default()
    };
    json!({"ok": !paths.is_empty(), "paths": paths})
}


pub fn pick_folder(parent: Option<&WebviewWindow>) -> Value {
    let path = with_parent(rfd::FileDialog::new(), parent)
        .pick_folder()
        .map(|p| path_string(&p))
        .unwrap_or_default();
    json!({"ok": !path.is_empty(), "path": path})
}


fn save_filter_for_name(name: &str) -> (&'static str, Vec<&'static str>) {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "json" => ("技能导出 (*.json)", vec!["json"]),
        "png" | "jpg" | "jpeg" | "webp" => rfd_filter("image"),
        _ => rfd_filter("output"),
    }
}


pub fn pick_save_file(default_name: &str, parent: Option<&WebviewWindow>) -> Value {
    let raw = if default_name.trim().is_empty() {
        "output.webm"
    } else {
        default_name.trim()
    };
    let path = Path::new(raw);
    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .unwrap_or("output.webm");
    let (label, extensions) = save_filter_for_name(filename);
    let mut dialog = rfd::FileDialog::new()
        .set_file_name(filename)
        .add_filter(label, &extensions)
        .add_filter("所有文件 (*.*)", &["*"]);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && parent.is_dir() {
            dialog = dialog.set_directory(parent);
        }
    }
    let chosen = with_parent(dialog, parent).save_file();
    let chosen_path = chosen.map(|p| path_string(&p)).unwrap_or_default();
    json!({"ok": !chosen_path.is_empty(), "path": chosen_path})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::CLI_EXE_NAME;

    #[test]
    fn file_filters_match_python_verbatim() {
        assert_eq!(FILE_FILTERS.len(), 7);
        assert_eq!(filter_label("image"), "图片 (*.png;*.jpg;*.jpeg;*.webp)");
        assert_eq!(filter_label("audio"), "音频 (*.wav;*.webm;*.mkv)");
        assert_eq!(filter_label("exe"), "可执行文件 (*.exe)");
        assert_eq!(filter_label("any"), "所有文件 (*.*)");
        assert_eq!(filter_label("unknown"), "所有文件 (*.*)");
    }

    #[test]
    fn rfd_filter_uses_bare_extensions() {
        assert_eq!(rfd_filter("image"), ("图片 (*.png;*.jpg;*.jpeg;*.webp)", vec!["png", "jpg", "jpeg", "webp"]));
        assert_eq!(rfd_filter("video"), ("视频 (*.webm;*.mkv)", vec!["webm", "mkv"]));
        assert_eq!(rfd_filter("exe"), ("可执行文件 (*.exe)", vec!["exe"]));
        assert!(rfd_filter("any").1.is_empty());
        assert!(rfd_filter("unknown").1.is_empty());
    }

    #[test]
    fn save_filter_matches_default_name_extension() {
        assert_eq!(save_filter_for_name("out.png"), ("图片 (*.png;*.jpg;*.jpeg;*.webp)", vec!["png", "jpg", "jpeg", "webp"]));
        assert_eq!(save_filter_for_name("out.WEBP"), ("图片 (*.png;*.jpg;*.jpeg;*.webp)", vec!["png", "jpg", "jpeg", "webp"]));
        assert_eq!(save_filter_for_name("output.webm"), ("视频 (*.webm;*.mkv)", vec!["webm", "mkv"]));
        assert_eq!(save_filter_for_name("my.skill.json"), ("技能导出 (*.json)", vec!["json"]));
        assert_eq!(save_filter_for_name("no-ext"), ("视频 (*.webm;*.mkv)", vec!["webm", "mkv"]));
    }

    #[test]
    fn match_ext_matches_python_extensions() {
        assert!(match_ext("a.PNG", "图片 (*.png;*.jpg;*.jpeg;*.webp)"));
        assert!(match_ext("movie.mkv", "视频 (*.webm;*.mkv)"));
        assert!(match_ext("model.safetensors", "LoRA (*.safetensors)"));
        assert!(match_ext("anything.txt", "所有文件 (*.*)"));
        assert!(!match_ext("a.jpg", "视频 (*.webm;*.mkv)"));
        assert!(match_ext("x.exe", "可执行文件 (*.exe)"));
    }

    #[test]
    fn normalize_path_cmd_matches_python_semantics() {

        let empty = normalize_path_cmd("  ");
        assert_eq!(empty["ok"], true);
        assert_eq!(empty["path"], "");
        assert_eq!(empty["exists"], false);
        assert_eq!(empty["isDir"], false);
        assert_eq!(empty["error"], "请输入路径");


        let missing = normalize_path_cmd("C:\\__h3_definitely_missing__\\x");
        assert_eq!(missing["ok"], true);
        assert_eq!(missing["exists"], false);
        assert!(missing["error"].as_str().unwrap().starts_with("路径不存在："));


        let present = normalize_path_cmd(&path_string(&app_dir()));
        assert_eq!(present["exists"], true);
        assert_eq!(present["isDir"], true);
        assert_eq!(present["error"], "");
    }

    #[test]
    fn list_dir_filters_and_skips_hidden() {
        use std::fs;
        let dir = std::env::temp_dir().join(format!("h3-listdir-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("subdir")).unwrap();
        fs::write(dir.join("a.png"), b"png").unwrap();
        fs::write(dir.join("b.webm"), b"webm").unwrap();
        fs::write(dir.join(".hidden.png"), b"hidden").unwrap();

        let any = list_dir(&path_string(&dir), "any");
        assert_eq!(any["ok"], true);
        let files = any["files"].as_array().unwrap();
        assert!(files.iter().any(|f| f["name"] == "a.png"));
        assert!(files.iter().any(|f| f["name"] == "b.webm"));
        assert!(!files.iter().any(|f| f["name"] == ".hidden.png"));
        assert_eq!(any["dirs"].as_array().unwrap().len(), 1);
        assert_eq!(any["dirs"][0]["name"], "subdir");

        let image = list_dir(&path_string(&dir), "image");
        let img_files = image["files"].as_array().unwrap();
        assert_eq!(img_files.len(), 1);
        assert_eq!(img_files[0]["name"], "a.png");

        let missing = list_dir("C:\\__h3_missing_dir__", "any");
        assert_eq!(missing["ok"], false);
        assert_eq!(missing["error"], "目录不存在或不可读");
        assert_eq!(missing["dirs"], json!([]));
        assert_eq!(missing["files"], json!([]));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn browse_config_shape_and_remember_dir() {
        let cfg = browse_config("");
        assert_eq!(cfg["ok"], true);
        assert_eq!(cfg["filters"].as_array().unwrap().len(), 7);
        assert_eq!(cfg["roots"].as_array().unwrap().len(), 2);
        assert_eq!(cfg["roots"][0]["name"], "程序目录");
        assert_eq!(cfg["roots"][1]["name"], "用户目录");
        assert!(Path::new(cfg["lastDir"].as_str().unwrap()).is_dir());

        assert_eq!(remember_dir_path(""), None);
        assert_eq!(remember_dir_path("D:\\models").unwrap(), "D:\\models");
    }

    #[test]
    fn cli_info_and_validate_cli_shape() {
        let info = get_cli_info(Engine::Video, "C:\\tools\\h3-ncnn-vulkan.exe", "C:\\tools");
        let keys: Vec<&str> = info.as_object().unwrap().keys().map(String::as_str).collect();
        for key in ["path", "dir", "exists", "configPath", "engine"] {
            assert!(keys.contains(&key), "getCliInfo 缺字段: {}", key);
        }
        assert_eq!(info["engine"], "video");

        assert_eq!(validate_cli("", Engine::Video, "C:\\tools"), json!({"ok": false, "errors": ["未选择文件"]}));
        assert_eq!(validate_cli("C:\\__missing__.exe", Engine::Video, "C:\\tools"),
                   json!({"ok": false, "errors": ["所选路径不是有效文件"]}));

    }

    #[test]
    fn map_contains_cli_exe_name() {

        assert_eq!(CLI_EXE_NAME, "h3-ncnn-vulkan.exe");
    }
}
