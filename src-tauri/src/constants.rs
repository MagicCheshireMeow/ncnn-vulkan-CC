

use std::path::PathBuf;


pub const APP_TITLE: &str = "ncnn vulkan CC";


pub const VERSION: &str = "3.14.0";

pub const CONFIG_FILE: &str = "ncnn vulkan CC-config.json";

pub const CLI_EXE_NAME: &str = "h3-ncnn-vulkan.exe";

pub const QUEUE_FILE_NAME: &str = "generation-queue.json";

pub const QUEUE_FILE_VERSION: u32 = 1;

pub const CONFIG_TMP_SUFFIX: &str = ".tmp";


pub const BACKDROP_MODES: [&str; 3] = ["mica", "acrylic", "off"];

pub const BACKDROP_DEFAULT: &str = "mica";


pub const GITHUB_MIRROR_URL_PATTERN: &str = r"^https?://[A-Za-z0-9.-]+(:\d+)?/$";

pub const GITHUB_DOWNLOAD_PREFIX: &str = "https://github.com/";

pub const VALID_MIRROR_MODES: [&str; 2] = ["replace", "concat"];


pub fn user_agent() -> String {
    format!("ncnn-vulkan-CC/{}", VERSION)
}


pub fn app_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}


pub fn config_path() -> PathBuf {
    app_dir().join(CONFIG_FILE)
}


pub fn queue_path() -> PathBuf {
    app_dir().join(QUEUE_FILE_NAME)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_match_python_literals() {
        assert_eq!(APP_TITLE, "ncnn vulkan CC");
        assert_eq!(VERSION, "3.14.0");
        assert_eq!(CONFIG_FILE, "ncnn vulkan CC-config.json");
        assert_eq!(QUEUE_FILE_NAME, "generation-queue.json");
        assert_eq!(QUEUE_FILE_VERSION, 1);
        assert_eq!(CLI_EXE_NAME, "h3-ncnn-vulkan.exe");
        assert_eq!(BACKDROP_MODES, ["mica", "acrylic", "off"]);
        assert_eq!(BACKDROP_DEFAULT, "mica");
        assert_eq!(VALID_MIRROR_MODES, ["replace", "concat"]);
        assert_eq!(GITHUB_DOWNLOAD_PREFIX, "https://github.com/");
    }

    #[test]
    fn config_path_uses_app_dir() {
        assert_eq!(config_path(), app_dir().join(CONFIG_FILE));
        assert!(config_path().ends_with(CONFIG_FILE));
        assert_eq!(queue_path(), app_dir().join(QUEUE_FILE_NAME));
        assert!(queue_path().ends_with(QUEUE_FILE_NAME));
    }
}
