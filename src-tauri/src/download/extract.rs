

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Component, Path, PathBuf};

use serde_json::json;
use zip::ZipArchive;

use crate::config::store::ConfigStore;
use crate::engine::Engine;


pub fn detect_top_dir<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    exe_name: &str,
) -> Result<Option<String>, String> {
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|e| e.to_string())?;
        let name = entry.name().replace('\\', "/");
        let basename = name.rsplit('/').next().unwrap_or("");
        if basename.eq_ignore_ascii_case(exe_name) {
            let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty()).collect();
            if parts.len() >= 2 {
                return Ok(Some(parts[0].to_string()));
            }
            return Ok(None);
        }
    }
    Err(format!("zip 中未找到可执行文件: {}", exe_name))
}


pub fn safe_zip_entry(name: &str) -> bool {
    let normalized = name.replace('\\', "/");
    !Path::new(&normalized)
        .components()
        .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
}


pub fn extract_program_zip(
    zip_path: &Path,
    root: &Path,
    exe_name: &str,
) -> Result<PathBuf, String> {
    let file = File::open(zip_path).map_err(|e| format!("打开 zip 失败: {}", e))?;
    let mut archive = ZipArchive::new(BufReader::new(file)).map_err(|e| format!("读取 zip 失败: {}", e))?;
    let top_dir = detect_top_dir(&mut archive, exe_name)?;

    std::fs::create_dir_all(root).map_err(|e| format!("创建目录失败: {}", e))?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| e.to_string())?;
        let name = entry.name().replace('\\', "/");
        if !safe_zip_entry(&name) {
            return Err(format!("拒绝路径穿越的 zip 条目: {}", name));
        }
        let out = root.join(&name);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut target = File::create(&out).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut target).map_err(|e| e.to_string())?;
        }
    }

    let exe_rel = match &top_dir {
        Some(dir) => Path::new(dir).join(exe_name),
        None => PathBuf::from(exe_name),
    };
    let exe_path = root.join(exe_rel);
    if !exe_path.is_file() {
        return Err(format!("解压后未找到可执行文件: {}", exe_path.display()));
    }


    let mut magic = [0u8; 2];
    let mut f = File::open(&exe_path).map_err(|e| e.to_string())?;
    let read = f.read(&mut magic).map_err(|e| e.to_string())?;
    if read < 2 || &magic != b"MZ" {
        return Err(format!("解压出的文件不是有效的可执行文件: {}", exe_path.display()));
    }
    Ok(exe_path)
}


pub fn commit_program_config(
    store: &ConfigStore,
    engine: Engine,
    version: &str,
    cli_dir: &Path,
) -> serde_json::Value {
    let key = engine.key();
    let dir = cli_dir.to_string_lossy().into_owned();
    let mut patch = json!({
        "engines": {
            key: {
                "version": version,
                "cliDir": dir,
            }
        }
    });
    if engine == Engine::Video {
        patch["program"] = json!({"version": version, "cliDir": dir});
    }
    store.save(&patch)
}


pub fn cleanup_zip(zip_path: &Path) -> Result<(), String> {
    match std::fs::remove_file(zip_path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}


pub const RESTART_TOAST: &str = "更新已就绪，下次启动生效";

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::{FileOptions, ZipWriter};

    fn make_zip(dir: &Path, exe_name: &str, top: Option<&str>) -> PathBuf {
        let path = dir.join("program.zip");
        let file = File::create(&path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options: FileOptions<()> = FileOptions::default();
        let entry = match top {
            Some(t) => format!("{}/{}", t, exe_name),
            None => exe_name.to_string(),
        };
        writer.start_file(entry, options).unwrap();
        writer.write_all(b"MZfake-exe-content").unwrap();
        writer.start_file("readme.txt", options).unwrap();
        writer.write_all(b"readme").unwrap();
        writer.finish().unwrap();
        path
    }

    #[test]
    fn d13_extract_zip_with_top_dir() {
        let dir = std::env::temp_dir().join(format!("h3-extract-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip = make_zip(&dir, "h3-ncnn-vulkan.exe", Some("h3-ncnn-vulkan-20260101-windows"));
        let root = dir.join("app");
        let exe = extract_program_zip(&zip, &root, "h3-ncnn-vulkan.exe").unwrap();
        assert!(exe.ends_with("h3-ncnn-vulkan-20260101-windows/h3-ncnn-vulkan.exe"));
        assert!(exe.is_file());
        assert!(root.join("readme.txt").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn d13_extract_zip_without_top_dir() {
        let dir = std::env::temp_dir().join(format!("h3-extract-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip = make_zip(&dir, "tool.exe", None);
        let root = dir.join("app");
        let exe = extract_program_zip(&zip, &root, "tool.exe").unwrap();
        assert!(exe.ends_with("tool.exe"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn d15_safe_zip_entry_rejects_traversal() {
        assert!(safe_zip_entry("dir/file.txt"));
        assert!(!safe_zip_entry("../evil"));
        assert!(!safe_zip_entry("dir/../../evil"));
        assert!(!safe_zip_entry("C:/evil"));
    }

    #[test]
    fn d_detect_top_dir_missing_exe() {
        let dir = std::env::temp_dir().join(format!("h3-extract-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip = make_zip(&dir, "other.exe", Some("top"));
        let file = File::open(&zip).unwrap();
        let mut archive = ZipArchive::new(file).unwrap();
        assert!(detect_top_dir(&mut archive, "missing.exe").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn v3511_extract_rejects_truncated_pe_magic() {
        let dir = std::env::temp_dir().join(format!("h3-extract-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("empty.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = ZipWriter::new(file);
            let options: FileOptions<()> = FileOptions::default();
            writer.start_file("tool.exe", options).unwrap();
            writer.write_all(b"M").unwrap();
            writer.finish().unwrap();
        }
        let root = dir.join("app");
        assert!(extract_program_zip(&zip_path, &root, "tool.exe").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
