

use serde_json::Value;

use crate::constants::GITHUB_DOWNLOAD_PREFIX;


pub use crate::config::migrate::validate_github_mirror_url;


pub fn apply_github_mirror(url: &str, config: Option<&Value>) -> String {
    let Some(cfg) = config else {
        return url.to_string();
    };
    if !cfg.is_object() {
        return url.to_string();
    }
    let enabled = cfg
        .get("enabled")
        .map(|v| v.as_bool().unwrap_or(false))
        .unwrap_or(false);
    if !enabled {
        return url.to_string();
    }
    let text = if url.is_empty() { String::new() } else { url.to_string() };
    if !text.starts_with(GITHUB_DOWNLOAD_PREFIX) {
        return text;
    }
    let mirror = cfg
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if !validate_github_mirror_url(&mirror) {
        return text;
    }
    let mode = cfg
        .get("mode")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
        .unwrap_or("replace");
    if mode == "concat" {
        return format!("{}{}", mirror, text);
    }
    text.replacen(GITHUB_DOWNLOAD_PREFIX, &mirror, 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;


    const ORIGINAL: &str = "https://github.com/nihui/h3-ncnn-vulkan/releases/download/20261127/h3-ncnn-vulkan-20261127-windows.zip";
    const MIRROR: &str = "https://gh.linkease.net:5443/";


    #[test]
    fn validate_rejects_eleven_invalid_forms() {
        let invalid = [
            "",
            "  ",
            "https://gh.linkease.net",
            "https://gh.linkease.net/path/",
            "https://gh.linkease.net/?q=1",
            "https://gh linkease.net/",
            " https://gh.linkease.net/",
            "https://gh.linkease.net/ ",
            "ftp://gh.linkease.net/",
            "https://gh.linkease.net//",
            "https://gh.linkease.net:abc/",
        ];
        assert_eq!(invalid.len(), 11, "11 类非法输入");
        for url in invalid {
            assert!(!validate_github_mirror_url(url), "必须拒绝: {:?}", url);
        }

        assert!(validate_github_mirror_url(MIRROR));
        assert!(validate_github_mirror_url("http://127.0.0.1:5443/"));
        assert!(validate_github_mirror_url("https://gh.linkease.net/"));
    }


    #[test]
    fn user_example_replace_and_concat_verbatim() {
        let replace = json!({"enabled": true, "url": MIRROR, "mode": "replace"});
        let concat = json!({"enabled": true, "url": MIRROR, "mode": "concat"});
        assert_eq!(
            apply_github_mirror(ORIGINAL, Some(&replace)),
            "https://gh.linkease.net:5443/nihui/h3-ncnn-vulkan/releases/download/20261127/h3-ncnn-vulkan-20261127-windows.zip",
            "replace 必须只替换前缀一次"
        );
        assert_eq!(
            apply_github_mirror(ORIGINAL, Some(&concat)),
            "https://gh.linkease.net:5443/https://github.com/nihui/h3-ncnn-vulkan/releases/download/20261127/h3-ncnn-vulkan-20261127-windows.zip",
            "concat 必须拼接完整原 URL"
        );
    }


    #[test]
    fn non_github_urls_never_rewritten() {
        let cfg = json!({"enabled": true, "url": MIRROR, "mode": "replace"});
        let untouched = [
            "https://huggingface.co/nihui-szyl/h3-ncnn/resolve/main/a.bin",
            "https://www.modelscope.cn/api/v1/models/nihuisyzl/h3-ncnn/repo",
            "https://api.github.com/repos/nihui/h3-ncnn-vulkan/releases/latest",
            "HTTPS://GITHUB.COM/nihui/h3-ncnn-vulkan/releases/a.zip",
            "https://github.com.evil.com/nihui/a.zip",
            "https://github.com.cn/nihui/a.zip",
            "http://github.com/nihui/a.zip",
        ];
        for url in untouched {
            assert_eq!(apply_github_mirror(url, Some(&cfg)), url, "不得改写: {}", url);
        }
    }


    #[test]
    fn disabled_or_invalid_config_is_noop() {
        let disabled = json!({"enabled": false, "url": MIRROR, "mode": "replace"});
        assert_eq!(apply_github_mirror(ORIGINAL, Some(&disabled)), ORIGINAL);
        let bad_url = json!({"enabled": true, "url": "not-a-url", "mode": "replace"});
        assert_eq!(apply_github_mirror(ORIGINAL, Some(&bad_url)), ORIGINAL);
        assert_eq!(apply_github_mirror(ORIGINAL, Some(&json!("bad"))), ORIGINAL);
        assert_eq!(apply_github_mirror(ORIGINAL, None), ORIGINAL);
    }
}
