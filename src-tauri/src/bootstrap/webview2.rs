

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::json;

use crate::config::store::ConfigStore;
use crate::constants::app_dir;

use super::win32_progress;


pub const WEBVIEW2_PROMPT_TEXT: &str = "未检测到WebView2，程序不可用，请手动指定或下载安装";
pub const WEBVIEW2_DIALOG_TITLE: &str = "ncnn vulkan CC · WebView2 未安装";
pub const WEBVIEW2_BUTTON_SPECIFY: &str = "指定";
pub const WEBVIEW2_BUTTON_DOWNLOAD: &str = "下载安装";
pub const WEBVIEW2_PROGRESS_TITLE: &str = "正在安装 WebView2 Runtime";
pub const WEBVIEW2_BOOTSTRAP_URL: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";
pub const WEBVIEW2_INSTALLER_NAME: &str = "MicrosoftEdgeWebview2Setup.exe";
pub const WEBVIEW2_INSTALLER_PREFIX: &str = "MicrosoftEdgeWebview2Setup";
pub const WEBVIEW2_SILENT_ARGS: [&str; 2] = ["/silent", "/install"];
pub const WEBVIEW2_FORCE_ENV: &str = "H3_FORCE_NO_WEBVIEW2";
pub const WEBVIEW2_CLSID: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";


pub const WEBVIEW2_REG_PATHS: [(&str, &str); 3] = [
    ("HKLM", r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"),
    ("HKLM", r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"),
    ("HKCU", r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"),
];


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    None = 0,
    Specify = 1,
    Download = 2,
}


pub fn registry_values_hit(pv: &str, name: &str, display_name: &str) -> bool {
    let product_name = format!("{} {}", name, display_name).to_lowercase();
    !pv.trim().is_empty() || product_name.contains("webview2")
}


pub fn is_version_dir_name(name: &str) -> bool {
    let parts: Vec<&str> = name.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}


pub fn install_dir_entries_hit(entries: &[String]) -> bool {
    entries.iter().any(|e| is_version_dir_name(e))
}


pub fn force_missing(value: Option<&str>) -> bool {
    value == Some("1")
}


pub fn installer_file_name(pid: u32, token_hex: &str) -> String {
    format!("{}-{}-{}.exe", WEBVIEW2_INSTALLER_PREFIX, pid, token_hex)
}


#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(
        root: isize, sub_key: *const u16, options: u32, sam: u32, result: *mut isize,
    ) -> i32;
    fn RegQueryValueExW(
        key: isize, name: *const u16, reserved: *mut u32, kind: *mut u32,
        data: *mut u8, len: *mut u32,
    ) -> i32;
    fn RegCloseKey(key: isize) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
fn registry_hit() -> bool {

    const HKEY_LOCAL_MACHINE: isize = 0x80000002u32 as i32 as isize;
    const HKEY_CURRENT_USER: isize = 0x80000001u32 as i32 as isize;
    const KEY_READ: u32 = 0x20019;

    for (root_name, subkey) in WEBVIEW2_REG_PATHS.iter() {
        let root = if *root_name == "HKLM" { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
        let key_path = wide(subkey);
        let mut handle: isize = 0;
        let opened = unsafe {
            RegOpenKeyExW(root, key_path.as_ptr(), 0, KEY_READ, &mut handle)
        };
        if opened != 0 || handle == 0 {
            crate::diagnostics::log(format!(
                "webview2:registry_open_failed root={} rc={} subkey={}",
                root_name, opened, subkey
            ));
            continue;
        }
        let mut values: [String; 3] = [String::new(), String::new(), String::new()];
        for (idx, value_name) in ["pv", "name", "displayname"].iter().enumerate() {
            let name_wide = wide(value_name);
            let mut kind = 0u32;
            let mut buffer = [0u16; 512];
            let mut len = (buffer.len() * 2) as u32;
            let rc = unsafe {
                RegQueryValueExW(
                    handle, name_wide.as_ptr(), std::ptr::null_mut(), &mut kind,
                    buffer.as_mut_ptr() as *mut u8, &mut len,
                )
            };
            if rc == 0 {
                values[idx] = String::from_utf16_lossy(&buffer[..(len as usize / 2)]);
            }
        }
        let hit = registry_values_hit(&values[0], &values[1], &values[2]);
        crate::diagnostics::log(format!(
            "webview2:registry_check root={} pv={:?} name={:?} displayname={:?} hit={}",
            root_name, values[0], values[1], values[2], hit
        ));
        unsafe { let _ = RegCloseKey(handle); }
        if hit {
            return true;
        }
    }
    false
}

#[cfg(target_os = "windows")]
fn install_dir_hit() -> bool {
    for env_name in ["ProgramFiles(x86)", "ProgramFiles"].iter() {
        let base = match std::env::var(env_name) {
            Ok(v) if !v.is_empty() => v,
            _ => continue,
        };
        let application_dir = Path::new(&base)
            .join("Microsoft").join("EdgeWebView").join("Application");
        if let Ok(entries) = std::fs::read_dir(&application_dir) {
            let dirs: Vec<String> = entries
                .filter_map(|e| e.ok())
                .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
                .filter_map(|e| e.file_name().into_string().ok())
                .collect();
            if install_dir_entries_hit(&dirs) {
                return true;
            }
        }
    }
    false
}


#[cfg(target_os = "windows")]
fn install_dir_hit_local_appdata() -> bool {
    for env_name in ["LOCALAPPDATA", "USERPROFILE"].iter() {
        let base = match std::env::var(env_name) {
            Ok(v) if !v.is_empty() => PathBuf::from(v),
            _ => continue,
        };
        let application_dir = if *env_name == "USERPROFILE" {
            base.join("AppData").join("Local").join("Microsoft")
                .join("EdgeWebView").join("Application")
        } else {
            base.join("Microsoft").join("EdgeWebView").join("Application")
        };
        if let Ok(entries) = std::fs::read_dir(&application_dir) {
            let dirs: Vec<String> = entries
                .filter_map(|e| e.ok())
                .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
                .filter_map(|e| e.file_name().into_string().ok())
                .collect();
            if install_dir_entries_hit(&dirs) {
                crate::diagnostics::log(format!(
                    "webview2:install_dir_hit_local_appdata={}",
                    application_dir.display()
                ));
                return true;
            }
        }
    }
    false
}


pub fn is_installed() -> bool {
    #[cfg(target_os = "windows")]
    {
        if registry_hit() {
            crate::diagnostics::log("webview2:is_installed=true via registry");
            return true;
        }
        if install_dir_hit() {
            crate::diagnostics::log("webview2:is_installed=true via program_files");
            return true;
        }
        let hit = install_dir_hit_local_appdata();
        crate::diagnostics::log(format!(
            "webview2:is_installed={} via local_appdata",
            hit
        ));
        hit
    }
    #[cfg(not(target_os = "windows"))]
    { false }
}


pub fn cleanup_pending_files() -> (usize, usize) {
    let store = ConfigStore::default_path();
    let root = store.load();
    let pending = root
        .get("updateManager")
        .and_then(|u| u.get("cleanup"))
        .and_then(|c| c.get("pendingFiles"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if pending.is_empty() {
        return (0, 0);
    }
    let mut remaining = Vec::new();
    let mut removed = 0usize;
    for value in &pending {
        if let Some(p) = value.as_str() {
            let file = PathBuf::from(p);
            if file.is_file() {
                if std::fs::remove_file(&file).is_ok() {
                    removed += 1;
                } else {
                    remaining.push(value.clone());
                }
            }
        }
    }
    if remaining.len() != pending.len() {

        let _ = store.patch("cleanup", "pendingFiles", &json!(remaining));
    }
    (removed, remaining.len())
}


fn installer_base_dir() -> Option<PathBuf> {
    for env_name in ["TMP", "TEMP", "TMPDIR"].iter() {
        if let Ok(dir) = std::env::var(env_name) {
            if !dir.is_empty() && Path::new(&dir).is_dir() {
                return Some(PathBuf::from(dir));
            }
        }
    }
    let fallback = std::env::temp_dir();
    if fallback.is_dir() { Some(fallback) } else { None }
}


pub fn installer_path() -> Option<PathBuf> {
    let base = installer_base_dir().unwrap_or_else(app_dir);
    let token = format!("{:08x}", std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0));
    Some(base.join(installer_file_name(std::process::id(), &token)))
}


pub fn download_bootstrapper(
    dest: &Path,
    cancel: &AtomicBool,
    progress: impl Fn(u32),
) -> Result<u64, String> {
    let part = dest.with_extension("exe.part");
    let dest_owned = dest.to_path_buf();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;

    rt.block_on(async move {


        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?;
        let response = client
            .get(WEBVIEW2_BOOTSTRAP_URL)
            .header("User-Agent", format!("ncnn-vulkan-cc/{}", crate::VERSION))
            .header("Accept", "*/*")
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !response.status().is_success() {
            return Err(format!(
                "下载 WebView2 安装包失败：HTTP {}",
                response.status().as_u16()
            ));
        }
        let total = response.content_length().unwrap_or(0);
        let mut stream = response.bytes_stream();
        let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        use std::io::Write;
        let mut written = 0u64;
        loop {
            if cancel.load(Ordering::SeqCst) {
                let _ = std::fs::remove_file(&part);
                return Err("已取消".to_string());
            }
            let next = tokio::time::timeout(Duration::from_secs(60), stream.next())
                .await
                .map_err(|_| "下载 WebView2 安装包超时（等待数据超时）".to_string())?;
            let Some(chunk) = next else { break; };
            let chunk = chunk.map_err(|e| e.to_string())?;
            file.write_all(&chunk).map_err(|e| e.to_string())?;
            written += chunk.len() as u64;
            if total > 0 {
                progress(((written * 100) / total) as u32);
            }
        }
        drop(file);
        std::fs::rename(&part, &dest_owned).map_err(|e| e.to_string())?;
        Ok(written)
    })
}


pub fn silent_install(installer: &Path) -> Result<i32, String> {
    let output = Command::new(installer)
        .args(WEBVIEW2_SILENT_ARGS)
        .current_dir(app_dir())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    Ok(output.status.code().unwrap_or(-1))
}


pub fn ensure_webview2() -> Result<(), i32> {
    crate::diagnostics::log("webview2:ensure_enter");

    let (removed, remaining) = cleanup_pending_files();
    crate::diagnostics::log(format!(
        "webview2:cleanup_pending removed={} remaining={}",
        removed, remaining
    ));

    let forced = force_missing(std::env::var(WEBVIEW2_FORCE_ENV).ok().as_deref());
    crate::diagnostics::log(format!("webview2:force_missing={}", forced));
    if !forced && is_installed() {
        crate::diagnostics::log("webview2:ensure_ok installed");
        return Ok(());
    }

    crate::diagnostics::log("webview2:show_choice_dialog");
    loop {
        let choice = win32_progress::choice_dialog();
        crate::diagnostics::log(format!("webview2:choice={:?}", choice));
        if choice == Choice::None {
            crate::diagnostics::log("webview2:ensure_exit user_closed_dialog code=0");
            return Err(0);
        }
        let (installer, need_download) = match choice {
            Choice::Specify => match win32_progress::pick_installer() {
                Some(p) => (p, false),
                None => continue,
            },
            Choice::Download => match installer_path() {
                Some(p) => (p, true),
                None => {
                    crate::diagnostics::log("webview2:ensure_exit no_writable_temp code=1");
                    eprintln!("找不到可写的临时目录，无法安装 WebView2");
                    return Err(1);
                }
            },
            Choice::None => unreachable!(),
        };
        crate::diagnostics::log(format!(
            "webview2:install_flow_start installer={} need_download={}",
            installer.display(),
            need_download
        ));
        match win32_progress::install_flow(&installer, need_download) {
            Ok(true) if is_installed() => {
                crate::diagnostics::log("webview2:ensure_ok installed after install");
                return Ok(());
            }
            Ok(false) => {
                crate::diagnostics::log("webview2:ensure_exit install_cancelled code=0");
                return Err(0);
            }
            _ => {
                crate::diagnostics::log("webview2:ensure_exit install_failed code=1");
                return Err(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_values_pv_nonempty_hits() {
        assert!(registry_values_hit("123.45", "", ""));
        assert!(registry_values_hit("  ", "Microsoft Edge", "WebView2 Runtime"));
    }

    #[test]
    fn registry_values_name_contains_webview2_case_insensitive() {
        assert!(registry_values_hit("", "", "WebView2 Runtime"));
        assert!(registry_values_hit("", "WEBVIEW2 RUNTIME", ""));
        assert!(registry_values_hit("", "microsoft webview2", ""));
    }

    #[test]
    fn registry_values_empty_never_hits() {
        assert!(!registry_values_hit("", "", ""));
        assert!(!registry_values_hit("   ", "Microsoft Edge", "Chromium"));
    }

    #[test]
    fn version_dir_name_strict_four_segments() {
        assert!(is_version_dir_name("120.0.2210.91"));
        assert!(is_version_dir_name("1.2.3.4"));
        assert!(!is_version_dir_name("120.0.2210"));
        assert!(!is_version_dir_name("120.0.2210.91.1"));
        assert!(!is_version_dir_name("120.0.2210.x"));
        assert!(!is_version_dir_name("v120.0.2210.91"));
        assert!(!is_version_dir_name(""));
    }

    #[test]
    fn install_dir_entries_mixed() {
        let entries = vec![
            "120.0.2210.91".to_string(),
            "1.2.3".to_string(),
            "some-file.txt".to_string(),
        ];
        assert!(install_dir_entries_hit(&entries));
        assert!(!install_dir_entries_hit(&["1.2.3".into(), "junk".into()]));
    }

    #[test]
    fn force_env_only_exact_one() {
        assert!(force_missing(Some("1")));
        assert!(!force_missing(Some("0")));
        assert!(!force_missing(Some("true")));
        assert!(!force_missing(None));
    }

    #[test]
    fn installer_file_name_matches_python_format() {
        assert_eq!(
            installer_file_name(1234, "deadbeef"),
            "MicrosoftEdgeWebview2Setup-1234-deadbeef.exe"
        );
    }

    #[test]
    fn constants_match_python_literals() {
        assert_eq!(WEBVIEW2_PROMPT_TEXT, "未检测到WebView2，程序不可用，请手动指定或下载安装");
        assert_eq!(WEBVIEW2_DIALOG_TITLE, "ncnn vulkan CC · WebView2 未安装");
        assert_eq!(WEBVIEW2_BOOTSTRAP_URL, "https://go.microsoft.com/fwlink/p/?LinkId=2124703");
        assert_eq!(WEBVIEW2_SILENT_ARGS, ["/silent", "/install"]);
        assert_eq!(WEBVIEW2_REG_PATHS.len(), 3);
    }
}
