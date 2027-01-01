

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::constants;
use tauri::Manager;

pub const APP_REPO: &str = "MagicCheshireMeow/ncnn-vulkan-CC";
pub const APP_GITHUB_URL: &str = "https://github.com/MagicCheshireMeow/ncnn-vulkan-CC";
pub const APP_GITHUB_RELEASES_URL: &str =
    "https://github.com/MagicCheshireMeow/ncnn-vulkan-CC/releases";
pub const APP_CNB_URL: &str = "https://cnb.cool/MagicCheshireMeow/ncnn-vulkan-CC";
pub const APP_CNB_RELEASES_URL: &str =
    "https://cnb.cool/MagicCheshireMeow/ncnn-vulkan-CC/-/releases";
pub const APP_GITHUB_LATEST_API: &str =
    "https://api.github.com/repos/MagicCheshireMeow/ncnn-vulkan-CC/releases/latest";
pub const APP_CNB_LATEST_URL: &str =
    "https://cnb.cool/MagicCheshireMeow/ncnn-vulkan-CC/-/releases/latest";
pub const APP_GITHUB_ASSET_PREFIX: &str =
    "https://github.com/MagicCheshireMeow/ncnn-vulkan-CC/releases/";
pub const APP_CNB_ASSET_PREFIX: &str =
    "https://cnb.cool/MagicCheshireMeow/ncnn-vulkan-CC/-/releases/";

pub const APP_EXE_ASSET: &str = "ncnn vulkan CC.exe";

pub const APP_EXE_ASSET_GITHUB: &str = "ncnn.vulkan.CC.exe";
pub const APP_CHECKSUMS_ASSET: &str = "SHA256SUMS.txt";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuiUpdateSnapshot {

    pub phase: String,
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub release_name: String,
    pub tag_name: String,
    pub published_at: String,
    pub html_url: String,
    pub notes: String,
    pub source: String,
    pub source_label: String,
    pub asset_name: String,
    pub asset_size: u64,
    pub downloaded: u64,
    pub progress: u64,
    pub asset_sha256: String,
    pub message: String,
    pub error: String,
    pub github_releases_url: String,
    pub cnb_releases_url: String,
}

impl Default for GuiUpdateSnapshot {
    fn default() -> Self {
        Self {
            phase: "idle".to_string(),
            current_version: constants::VERSION.to_string(),
            latest_version: String::new(),
            has_update: false,
            release_name: String::new(),
            tag_name: String::new(),
            published_at: String::new(),
            html_url: String::new(),
            notes: String::new(),
            source: String::new(),
            source_label: String::new(),
            asset_name: APP_EXE_ASSET.to_string(),
            asset_size: 0,
            downloaded: 0,
            progress: 0,
            asset_sha256: String::new(),
            message: "尚未检查更新".to_string(),
            error: String::new(),
            github_releases_url: APP_GITHUB_RELEASES_URL.to_string(),
            cnb_releases_url: APP_CNB_RELEASES_URL.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DownloadPlan {
    tag_name: String,
    latest_version: String,
    asset_name: String,
    asset_size: u64,
    exe_urls: Vec<String>,
    sums_urls: Vec<String>,
    source: String,
    source_label: String,
}

#[derive(Debug, Clone)]
struct InternalState {
    snapshot: GuiUpdateSnapshot,
    plan: Option<DownloadPlan>,
    staged_path: Option<PathBuf>,
    expected_sha256: Option<String>,
}


pub struct GuiUpdateState {
    inner: Mutex<InternalState>,
    busy: AtomicBool,
}

impl Default for GuiUpdateState {
    fn default() -> Self {
        Self {
            inner: Mutex::new(InternalState {
                snapshot: GuiUpdateSnapshot::default(),
                plan: None,
                staged_path: None,
                expected_sha256: None,
            }),
            busy: AtomicBool::new(false),
        }
    }
}

impl GuiUpdateState {
    pub fn snapshot(&self) -> GuiUpdateSnapshot {
        self.inner
            .lock()
            .map(|g| g.snapshot.clone())
            .unwrap_or_default()
    }

    fn update_snapshot<F: FnOnce(&mut GuiUpdateSnapshot)>(&self, f: F) {
        if let Ok(mut guard) = self.inner.lock() {
            f(&mut guard.snapshot);
        }
    }

    fn plan(&self) -> Option<DownloadPlan> {
        self.inner.lock().ok().and_then(|g| g.plan.clone())
    }
}

#[derive(Debug, Clone)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Debug, Clone)]
struct ReleaseInfo {
    tag_name: String,
    name: String,
    body: String,
    html_url: String,
    published_at: String,
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateSource {
    GitHub,
    Cnb,
}

impl UpdateSource {
    fn key(self) -> &'static str {
        match self {
            UpdateSource::GitHub => "github",
            UpdateSource::Cnb => "cnb",
        }
    }

    fn label(self) -> &'static str {
        match self {
            UpdateSource::GitHub => "GitHub",
            UpdateSource::Cnb => "CNB 备用源",
        }
    }
}

#[derive(Debug, Clone)]
struct CheckedUpdate {
    snapshot: GuiUpdateSnapshot,
    plan: DownloadPlan,
}

fn push_unique_url(urls: &mut Vec<String>, url: String) {
    if !url.is_empty() && !urls.iter().any(|item| item == &url) {
        urls.push(url);
    }
}

fn percent_encode_segment(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

fn release_asset_url(prefix: &str, tag_name: &str, asset_name: &str) -> String {
    format!(
        "{prefix}download/{}/{}",
        percent_encode_segment(tag_name.trim()),
        percent_encode_segment(asset_name.trim())
    )
}

fn cnb_release_asset_url(tag_name: &str, asset_name: &str) -> String {
    release_asset_url(APP_CNB_ASSET_PREFIX, tag_name, asset_name)
}

fn github_release_asset_url(tag_name: &str, asset_name: &str) -> String {
    release_asset_url(APP_GITHUB_ASSET_PREFIX, tag_name, asset_name)
}

fn github_exe_fallback_urls(tag_name: &str) -> Vec<String> {
    let mut urls = Vec::new();
    push_unique_url(&mut urls, github_release_asset_url(tag_name, APP_EXE_ASSET_GITHUB));
    push_unique_url(&mut urls, github_release_asset_url(tag_name, APP_EXE_ASSET));
    urls
}

fn build_exe_urls(source: UpdateSource, tag: &str, exe_asset: &ReleaseAsset) -> Vec<String> {
    let mut urls = Vec::new();
    match source {
        UpdateSource::GitHub => {
            push_unique_url(&mut urls, exe_asset.browser_download_url.clone());
            push_unique_url(&mut urls, cnb_release_asset_url(tag, APP_EXE_ASSET));
        }
        UpdateSource::Cnb => {
            push_unique_url(&mut urls, exe_asset.browser_download_url.clone());
            for url in github_exe_fallback_urls(tag) {
                push_unique_url(&mut urls, url);
            }
        }
    }
    urls
}

fn build_sums_urls(source: UpdateSource, tag: &str, sums_asset: &ReleaseAsset) -> Vec<String> {
    let mut urls = Vec::new();
    match source {
        UpdateSource::GitHub => {
            push_unique_url(&mut urls, sums_asset.browser_download_url.clone());
            push_unique_url(&mut urls, cnb_release_asset_url(tag, APP_CHECKSUMS_ASSET));
        }
        UpdateSource::Cnb => {
            push_unique_url(&mut urls, sums_asset.browser_download_url.clone());
            push_unique_url(&mut urls, github_release_asset_url(tag, APP_CHECKSUMS_ASSET));
        }
    }
    urls
}

fn parse_release_json(text: &str) -> Result<ReleaseInfo, String> {
    let value: Value = serde_json::from_str(text)
        .map_err(|e| format!("解析 GitHub Release 信息失败：{e}"))?;
    if value.get("tag_name").is_none() {
        if let Some(message) = value.get("message").and_then(|m| m.as_str()) {
            return Err(format!("GitHub API：{message}"));
        }
        return Err("GitHub Release 信息缺少 tag_name".to_string());
    }
    let tag_name = value
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if tag_name.is_empty() {
        return Err("GitHub Release 信息缺少版本标签".to_string());
    }
    let name = value
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let body = value
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let html_url = value
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let published_at = value
        .get("published_at")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mut assets = Vec::new();
    if let Some(list) = value.get("assets").and_then(|v| v.as_array()) {
        for item in list {
            let asset_name = item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let url = item
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if asset_name.is_empty() || url.is_empty() {
                continue;
            }
            let size = item.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            assets.push(ReleaseAsset {
                name: asset_name,
                browser_download_url: url,
                size,
            });
        }
    }
    Ok(ReleaseInfo {
        tag_name,
        name,
        body,
        html_url,
        published_at,
        assets,
    })
}

fn extract_next_data_json(html: &str) -> Result<&str, String> {
    let marker_pos = html
        .find("__NEXT_DATA__")
        .ok_or_else(|| "CNB Release 页面缺少 __NEXT_DATA__ 数据".to_string())?;
    let script_pos = html[..marker_pos]
        .rfind("<script")
        .ok_or_else(|| "CNB Release 页面结构异常：未找到脚本起始标签".to_string())?;
    let tag_end = html[marker_pos..]
        .find('>')
        .map(|offset| marker_pos + offset + 1)
        .ok_or_else(|| "CNB Release 页面结构异常：脚本标签未闭合".to_string())?;
    if script_pos >= tag_end {
        return Err("CNB Release 页面结构异常：脚本标签顺序异常".to_string());
    }
    let rest = &html[tag_end..];
    let content_end = rest
        .find("</script>")
        .ok_or_else(|| "CNB Release 页面结构异常：未找到脚本结束标签".to_string())?;
    let content = rest[..content_end].trim();
    if content.is_empty() {
        return Err("CNB Release 页面缺少发布数据".to_string());
    }
    Ok(content)
}

fn extract_tag_from_release_url(url: &str) -> Option<String> {
    let idx = url.find("/releases/tag/")?;
    let tail = &url[idx + "/releases/tag/".len()..];
    let tag = tail.split(&['?', '#', '/'][..]).next().unwrap_or("").trim();
    if tag.is_empty() {
        None
    } else {
        Some(percent_decode(tag))
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_cnb_release_html(html: &str, tag_hint: Option<&str>) -> Result<ReleaseInfo, String> {
    let json_text = extract_next_data_json(html)?;
    let root: Value = serde_json::from_str(json_text)
        .map_err(|e| format!("解析 CNB Release 页面数据失败：{e}"))?;
    let page = root
        .pointer("/props/pageProps")
        .ok_or_else(|| "CNB Release 页面缺少 pageProps".to_string())?;
    let release = page
        .pointer("/releasesDetailData/release")
        .filter(|value| !value.is_null())
        .ok_or_else(|| "CNB Release 页面未返回发布信息".to_string())?;
    let tag_name = release
        .get("tagRef")
        .and_then(|value| value.as_str())
        .map(|value| {
            value
                .strip_prefix("refs/tags/")
                .unwrap_or(value)
                .trim()
                .to_string()
        })
        .filter(|value| !value.is_empty())
        .or_else(|| {
            page.get("tagName")
                .and_then(|value| value.as_str())
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        })
        .or_else(|| tag_hint.map(|v| v.to_string()))
        .ok_or_else(|| "CNB Release 信息缺少版本标签".to_string())?;
    let name = release
        .get("title")
        .or_else(|| release.get("name"))
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let body = release
        .get("body")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    let published_at = release
        .get("publishedAt")
        .or_else(|| release.get("published_at"))
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    let html_url = format!(
        "{APP_CNB_RELEASES_URL}/tag/{}",
        percent_encode_segment(&tag_name)
    );
    let mut assets = Vec::new();
    if let Some(list) = release.get("assets").and_then(|value| value.as_array()) {
        for item in list {
            let asset_name = item
                .get("name")
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if asset_name.is_empty() {
                continue;
            }
            let size = item
                .get("sizeInByte")
                .or_else(|| item.get("size"))
                .and_then(|value| value.as_u64())
                .unwrap_or(0);
            assets.push(ReleaseAsset {
                browser_download_url: cnb_release_asset_url(&tag_name, &asset_name),
                name: asset_name,
                size,
            });
        }
    }
    Ok(ReleaseInfo {
        tag_name,
        name,
        body,
        html_url,
        published_at,
        assets,
    })
}

fn normalize_asset_name(name: &str) -> String {
    name.trim().to_ascii_lowercase().replace(' ', ".")
}

fn select_exe_asset(assets: &[ReleaseAsset]) -> Option<&ReleaseAsset> {
    assets.iter().find(|asset| {
        let normalized = normalize_asset_name(&asset.name);
        normalized == "ncnn.vulkan.cc.exe"
            || (normalized.starts_with("ncnn")
                && normalized.ends_with(".exe")
                && normalized.contains("vulkan"))
    })
}

fn select_sums_asset(assets: &[ReleaseAsset]) -> Option<&ReleaseAsset> {
    assets
        .iter()
        .find(|asset| asset.name.eq_ignore_ascii_case(APP_CHECKSUMS_ASSET))
}

fn clean_version(raw: &str) -> String {
    raw.trim()
        .trim_start_matches(['v', 'V'])
        .trim()
        .to_string()
}

fn parse_version(raw: &str) -> Vec<u64> {
    clean_version(raw)
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<u64>().ok())
        .collect()
}


pub fn version_gt(latest: &str, current: &str) -> bool {
    let a = parse_version(latest);
    let b = parse_version(current);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let n = a.len().max(b.len());
    for i in 0..n {
        let av = a.get(i).copied().unwrap_or(0);
        let bv = b.get(i).copied().unwrap_or(0);
        if av != bv {
            return av > bv;
        }
    }
    false
}


pub fn parse_checksum(text: &str, asset_name: &str) -> Option<String> {
    let wanted_exe = asset_name.to_ascii_lowercase().ends_with(".exe");
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(hash) = line.split_whitespace().next() else {
            continue;
        };
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let rest = line[hash.len()..].trim();
        let name = rest.trim_start_matches('*').trim();
        if name.eq_ignore_ascii_case(asset_name)
            || (wanted_exe && name.to_ascii_lowercase().ends_with(".exe"))
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn checked_from_release(
    release: ReleaseInfo,
    source: UpdateSource,
) -> Result<CheckedUpdate, String> {
    let exe_asset = select_exe_asset(&release.assets)
        .cloned()
        .ok_or_else(|| format!("最新版本缺少固定资产 {APP_EXE_ASSET}"))?;
    let sums_asset = select_sums_asset(&release.assets)
        .cloned()
        .ok_or_else(|| format!("最新版本缺少 {APP_CHECKSUMS_ASSET}，无法校验更新文件"))?;
    let latest_version = clean_version(&release.tag_name);
    let has_update = version_gt(&latest_version, constants::VERSION);
    let exe_urls = build_exe_urls(source, &release.tag_name, &exe_asset);
    let sums_urls = build_sums_urls(source, &release.tag_name, &sums_asset);
    let tag_for_plan = release.tag_name.clone();
    let asset_name_for_plan = APP_EXE_ASSET.to_string();
    let snapshot = GuiUpdateSnapshot {
        phase: if has_update { "available" } else { "up_to_date" }.to_string(),
        current_version: constants::VERSION.to_string(),
        latest_version: latest_version.clone(),
        has_update,
        release_name: if release.name.is_empty() {
            format!("{} {latest_version}", constants::APP_TITLE)
        } else {
            release.name
        },
        tag_name: release.tag_name,
        published_at: release.published_at,
        html_url: release.html_url,
        notes: release.body,
        source: source.key().to_string(),
        source_label: source.label().to_string(),
        asset_name: exe_asset.name.clone(),
        asset_size: exe_asset.size,
        downloaded: 0,
        progress: 0,
        asset_sha256: String::new(),
        message: if has_update {
            format!("发现新版本 {latest_version}（来源：{}）", source.label())
        } else {
            format!("当前已是最新版本 {latest_version}（来源：{}）", source.label())
        },
        error: String::new(),
        github_releases_url: APP_GITHUB_RELEASES_URL.to_string(),
        cnb_releases_url: APP_CNB_RELEASES_URL.to_string(),
    };
    let plan = DownloadPlan {
        tag_name: tag_for_plan,
        latest_version,
        asset_name: asset_name_for_plan,
        asset_size: exe_asset.size,
        exe_urls,
        sums_urls,
        source: source.key().to_string(),
        source_label: source.label().to_string(),
    };
    Ok(CheckedUpdate { snapshot, plan })
}

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .user_agent(constants::user_agent())
        .build()
        .map_err(|e| format!("创建网络客户端失败：{e}"))
}

async fn fetch_text_with_url(
    client: &reqwest::Client,
    url: &str,
    timeout_secs: u64,
) -> Result<(String, String), String> {
    let request = client
        .get(url)
        .header(
            "Accept",
            "application/vnd.github+json, text/html;q=0.9, application/json;q=0.8, */*;q=0.7",
        )
        .send();
    let response = match tokio::time::timeout(Duration::from_secs(timeout_secs), request).await {
        Ok(Ok(resp)) => resp,
        Ok(Err(err)) => return Err(format!("请求失败：{}", crate::net::client::describe_reqwest_error(&err))),
        Err(_) => return Err("请求超时".to_string()),
    };
    let final_url = response.url().to_string();
    let status = response.status();
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    let text = match tokio::time::timeout(Duration::from_secs(timeout_secs), response.text()).await {
        Ok(Ok(text)) => text,
        Ok(Err(err)) => return Err(format!("读取响应失败：{err}")),
        Err(_) => return Err("读取响应超时".to_string()),
    };
    Ok((text, final_url))
}

async fn fetch_first_text(
    client: &reqwest::Client,
    urls: &[String],
    timeout_secs: u64,
) -> Result<String, String> {
    if urls.is_empty() {
        return Err("没有可用的下载地址".to_string());
    }
    let mut errors = Vec::new();
    for (index, url) in urls.iter().enumerate() {
        match fetch_text_with_url(client, url, timeout_secs).await {
            Ok((text, _)) => {
                if index > 0 {
                    crate::diagnostics::log(format!("gui_update: 已从备用地址获取文本：{url}"));
                }
                return Ok(text);
            }
            Err(err) => {
                crate::diagnostics::log(format!("gui_update: 请求失败 {url}：{err}"));
                errors.push(format!("{url}：{err}"));
            }
        }
    }
    Err(format!("全部地址均请求失败：{}", errors.join("；")))
}

async fn fetch_github_checked(client: &reqwest::Client) -> Result<CheckedUpdate, String> {
    let (text, _) = fetch_text_with_url(client, APP_GITHUB_LATEST_API, 30).await?;
    let release = parse_release_json(&text)?;
    checked_from_release(release, UpdateSource::GitHub)
}

async fn fetch_cnb_checked(client: &reqwest::Client) -> Result<CheckedUpdate, String> {
    let (text, final_url) = fetch_text_with_url(client, APP_CNB_LATEST_URL, 45).await?;
    let tag_hint = extract_tag_from_release_url(&final_url);
    let release = parse_cnb_release_html(&text, tag_hint.as_deref())?;
    checked_from_release(release, UpdateSource::Cnb)
}

async fn fetch_checked_update() -> Result<CheckedUpdate, String> {
    let client = http_client()?;
    match fetch_github_checked(&client).await {
        Ok(checked) => Ok(checked),
        Err(github_err) => {
            crate::diagnostics::log(format!(
                "gui_update: GitHub 检查更新失败，尝试 CNB 备用源：{github_err}"
            ));
            fetch_cnb_checked(&client).await.map_err(|cnb_err| {
                format!("GitHub 检查更新失败：{github_err}；CNB 备用源也失败：{cnb_err}")
            })
        }
    }
}


pub async fn check_for_update(state: Arc<GuiUpdateState>) -> Result<GuiUpdateSnapshot, String> {
    if state.busy.swap(true, Ordering::SeqCst) {
        return Err("更新正在检查或下载中，请稍候".to_string());
    }
    state.update_snapshot(|snap| {
        snap.phase = "checking".to_string();
        snap.error.clear();
        snap.message = "正在检查更新…".to_string();
    });
    let result = fetch_checked_update().await;
    match result {
        Ok(checked) => {
            let snapshot = checked.snapshot.clone();
            let plan = checked.plan;
            if let Ok(mut guard) = state.inner.lock() {
                guard.snapshot = snapshot.clone();
                guard.plan = Some(plan);
                guard.staged_path = None;
                guard.expected_sha256 = None;
            }
            state.busy.store(false, Ordering::SeqCst);
            Ok(snapshot)
        }
        Err(err) => {
            state.update_snapshot(|snap| {
                snap.phase = "error".to_string();
                snap.message = "检查更新失败".to_string();
                snap.error = err.clone();
            });
            state.busy.store(false, Ordering::SeqCst);
            Err(err)
        }
    }
}

fn status_json(state: &GuiUpdateState) -> Value {
    json!({"ok": true, "state": state.snapshot()})
}

pub fn status_value(state: &GuiUpdateState) -> Value {
    status_json(state)
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn update_staging_paths(current_exe: &Path) -> (PathBuf, PathBuf, PathBuf) {
    (
        append_suffix(current_exe, ".update"),
        append_suffix(current_exe, ".update.part"),
        append_suffix(current_exe, ".old"),
    )
}

fn sha256_file_sync(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|e| format!("无法读取更新文件：{e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("读取更新文件失败：{e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect::<String>())
}

fn hex_digest(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{:02x}", b)).collect()
}

async fn download_one(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    total: u64,
    state: &GuiUpdateState,
) -> Result<String, String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("下载连接失败：{}", crate::net::client::describe_reqwest_error(&e)))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    let content_length = response.content_length().unwrap_or(0);
    let expected_total = if total > 0 { total } else { content_length };
    let mut file = tokio::fs::File::create(dest)
        .await
        .map_err(|e| format!("创建更新暂存文件失败：{e}"))?;
    let mut stream = response.bytes_stream();
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now() - Duration::from_millis(300);
    loop {
        let next = tokio::time::timeout(Duration::from_secs(30), stream.next()).await;
        let chunk = match next {
            Ok(Some(Ok(bytes))) => bytes,
            Ok(Some(Err(err))) => return Err(format!("下载中断：{err}")),
            Ok(None) => break,
            Err(_) => return Err("下载超时（30 秒无数据）".to_string()),
        };
        if chunk.is_empty() {
            continue;
        }
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("写入更新暂存文件失败：{e}"))?;
        hasher.update(&chunk);
        downloaded += chunk.len() as u64;
        if last_emit.elapsed() >= Duration::from_millis(150) {
            let progress = if expected_total > 0 {
                ((downloaded.min(expected_total) * 100) / expected_total).min(100)
            } else {
                0
            };
            state.update_snapshot(|snap| {
                snap.phase = "downloading".to_string();
                snap.downloaded = downloaded;
                snap.progress = progress;
            });
            last_emit = Instant::now();
        }
    }
    file.flush()
        .await
        .map_err(|e| format!("刷新更新暂存文件失败：{e}"))?;
    drop(file);
    let progress = if expected_total > 0 { 100 } else { 100 };
    state.update_snapshot(|snap| {
        snap.downloaded = downloaded;
        snap.progress = progress;
    });
    Ok(hex_digest(&hasher.finalize()))
}

async fn run_download_and_verify(
    state: Arc<GuiUpdateState>,
    plan: DownloadPlan,
) -> Result<(), String> {
    let client = http_client()?;
    let sums_text = fetch_first_text(&client, &plan.sums_urls, 30).await?;
    let expected_sha = parse_checksum(&sums_text, &plan.asset_name).ok_or_else(|| {
        format!(
            "无法从 {APP_CHECKSUMS_ASSET} 找到 {} 的校验值",
            plan.asset_name
        )
    })?;
    state.update_snapshot(|snap| {
        snap.asset_sha256 = expected_sha.clone();
        snap.message = "正在下载更新…".to_string();
    });

    let current_exe = std::env::current_exe().map_err(|e| format!("无法定位当前程序：{e}"))?;
    let (update_path, part_path, _backup_path) = update_staging_paths(&current_exe);


    if let Ok(meta) = fs::metadata(&update_path) {
        if meta.is_file()
            && (plan.asset_size == 0 || meta.len() == plan.asset_size)
            && sha256_file_sync(&update_path)
                .map(|h| h.eq_ignore_ascii_case(&expected_sha))
                .unwrap_or(false)
        {
            state.update_snapshot(|snap| {
                snap.phase = "ready".to_string();
                snap.downloaded = meta.len();
                snap.progress = 100;
                snap.message = format!(
                    "更新 {} 已下载并通过 SHA-256 校验，点击「重启并更新」完成安装。",
                    plan.latest_version
                );
            });
            if let Ok(mut guard) = state.inner.lock() {
                guard.staged_path = Some(update_path);
                guard.expected_sha256 = Some(expected_sha);
            }
            return Ok(());
        }
        let _ = fs::remove_file(&update_path);
    }
    let _ = fs::remove_file(&part_path);

    if plan.exe_urls.is_empty() {
        return Err("没有可用的更新下载地址".to_string());
    }
    let mut errors = Vec::new();
    for (index, url) in plan.exe_urls.iter().enumerate() {
        if index > 0 {
            crate::diagnostics::log(format!("gui_update: 尝试备用下载地址 {url}"));
        }
        state.update_snapshot(|snap| {
            snap.phase = "downloading".to_string();
            snap.downloaded = 0;
            snap.progress = 0;
            snap.error.clear();
            snap.message = format!("正在下载更新（{}）…", if index == 0 { "主源" } else { "备用源" });
        });
        match download_one(&client, url, &part_path, plan.asset_size, &state).await {
            Ok(sha) => {
                state.update_snapshot(|snap| {
                    snap.phase = "verifying".to_string();
                    snap.message = "正在校验更新文件…".to_string();
                });
                let len = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
                if plan.asset_size > 0 && len != plan.asset_size {
                    let msg = format!(
                        "更新文件大小不符（期望 {} 字节，实际 {} 字节）",
                        plan.asset_size, len
                    );
                    let _ = fs::remove_file(&part_path);
                    errors.push(format!("{url}：{msg}"));
                    continue;
                }
                if sha.eq_ignore_ascii_case(&expected_sha) {
                    fs::rename(&part_path, &update_path).map_err(|e| {
                        let _ = fs::remove_file(&part_path);
                        format!("保存更新暂存文件失败：{e}")
                    })?;
                    state.update_snapshot(|snap| {
                        snap.phase = "ready".to_string();
                        snap.downloaded = len;
                        snap.progress = 100;
                        snap.message = format!(
                            "更新 {} 已下载并通过 SHA-256 校验，点击「重启并更新」完成安装。",
                            plan.latest_version
                        );
                    });
                    if let Ok(mut guard) = state.inner.lock() {
                        guard.staged_path = Some(update_path);
                        guard.expected_sha256 = Some(expected_sha);
                    }
                    return Ok(());
                }
                let msg = format!(
                    "更新文件 SHA-256 校验失败（期望 {}，实际 {}）",
                    expected_sha, sha
                );
                let _ = fs::remove_file(&part_path);
                errors.push(format!("{url}：{msg}"));
            }
            Err(err) => {
                let _ = fs::remove_file(&part_path);
                errors.push(format!("{url}：{err}"));
            }
        }
    }
    Err(format!("全部下载源均失败：{}", errors.join("；")))
}

pub fn start_download(state: Arc<GuiUpdateState>) -> Result<Value, String> {
    if state.busy.swap(true, Ordering::SeqCst) {
        return Err("已有更新任务正在检查或下载".to_string());
    }
    let some_plan = state.plan();
    let snapshot = state.snapshot();
    if !snapshot.has_update {
        state.busy.store(false, Ordering::SeqCst);
        return Err(if snapshot.latest_version.is_empty() {
            "请先检查更新".to_string()
        } else {
            "当前已是最新版本".to_string()
        });
    }
    let plan = match some_plan {
        Some(plan) => plan,
        None => {
            state.busy.store(false, Ordering::SeqCst);
            return Err("请先检查更新".to_string());
        }
    };
    state.update_snapshot(|snap| {
        snap.phase = "downloading".to_string();
        snap.downloaded = 0;
        snap.progress = 0;
        snap.error.clear();
        snap.message = "准备下载更新…".to_string();
    });
    let task_state = state.clone();
    tauri::async_runtime::spawn(async move {
        let result = run_download_and_verify(task_state.clone(), plan).await;
        if let Err(err) = result {
            task_state.update_snapshot(|snap| {
                snap.phase = "error".to_string();
                snap.message = "下载或校验更新失败".to_string();
                snap.error = err.clone();
            });
        }
        task_state.busy.store(false, Ordering::SeqCst);
    });
    Ok(json!({"ok": true}))
}

fn ps_quote(value: &Path) -> String {
    let text = value.to_string_lossy();
    format!("'{}'", text.replace('\'', "''"))
}

fn ps_quote_str(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn build_update_script(
    target: &Path,
    update: &Path,
    backup: &Path,
    script: &Path,
    pid: u32,
) -> String {
    let work_dir = target
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    format!(
        r#"$ErrorActionPreference = 'Stop'
$target = {target}
$update = {update}
$backup = {backup}
$script = {script}
$workDir = {work_dir}
$pidToWait = {pid}
$deadline = (Get-Date).AddSeconds(60)
while ((Get-Process -Id $pidToWait -ErrorAction SilentlyContinue) -and ((Get-Date) -lt $deadline)) {{
    Start-Sleep -Milliseconds 250
}}
if (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue) {{ exit 1 }}
if (Test-Path -LiteralPath $backup) {{ Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue }}
try {{
    Move-Item -LiteralPath $target -Destination $backup -Force
    Move-Item -LiteralPath $update -Destination $target -Force
}} catch {{
    try {{ Set-Content -LiteralPath (Join-Path $env:TEMP 'ncnn-vulkan-cc-update-error.log') -Value $_.Exception.Message -Encoding UTF8 }} catch {{}}
    if ((Test-Path -LiteralPath $backup) -and (-not (Test-Path -LiteralPath $target))) {{
        Move-Item -LiteralPath $backup -Destination $target -Force -ErrorAction SilentlyContinue
    }}
    exit 1
}}
Start-Process -FilePath $target -WorkingDirectory $workDir
Start-Sleep -Milliseconds 800
Remove-Item -LiteralPath $script -Force -ErrorAction SilentlyContinue
"#,
        target = ps_quote(target),
        update = ps_quote(update),
        backup = ps_quote(backup),
        script = ps_quote(script),
        work_dir = ps_quote_str(&work_dir),
        pid = pid,
    )
}


pub fn apply_update(app: &tauri::AppHandle, state: &GuiUpdateState) -> Result<String, String> {
    // 用 busy 原子占位防止双击/并发调用启动两个替换脚本；成功进入 applying 后保持占位直到进程退出。
    let pre = state.snapshot();
    if pre.phase == "applying" {
        return Ok(pre.latest_version);
    }
    if state
        .busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("已有更新任务正在检查、下载或应用，请稍候".to_string());
    }
    let result = apply_update_inner(app, state);
    if result.is_err() {
        state.busy.store(false, Ordering::SeqCst);
    }
    result
}


fn apply_update_inner(app: &tauri::AppHandle, state: &GuiUpdateState) -> Result<String, String> {
    let snapshot = state.snapshot();
    let (staged_path, expected_sha, latest_version) = {
        let guard = state
            .inner
            .lock()
            .map_err(|_| "读取更新状态失败".to_string())?;
        (
            guard.staged_path.clone(),
            guard.expected_sha256.clone().unwrap_or_default(),
            guard.snapshot.latest_version.clone(),
        )
    };
    if snapshot.phase == "downloading" || snapshot.phase == "verifying" || snapshot.phase == "checking" {
        return Err("更新正在下载或校验中，请稍候".to_string());
    }
    if snapshot.phase == "applying" {
        return Ok(latest_version);
    }
    if !snapshot.has_update || snapshot.phase != "ready" {
        return Err("更新文件尚未准备完成，请先下载更新".to_string());
    }
    let update_path = match staged_path {
        Some(path) if path.is_file() => path,
        _ => {
            let current_exe = std::env::current_exe().map_err(|e| format!("无法定位当前程序：{e}"))?;
            let (candidate, _part, _backup) = update_staging_paths(&current_exe);
            if candidate.is_file() {
                candidate
            } else {
                return Err("更新暂存文件不存在，请重新下载".to_string());
            }
        }
    };
    if expected_sha.is_empty() {
        return Err("缺少更新文件校验值，请重新检查更新".to_string());
    }
    let actual_sha = sha256_file_sync(&update_path)?;
    if !actual_sha.eq_ignore_ascii_case(&expected_sha) {
        let _ = fs::remove_file(&update_path);
        return Err("更新文件 SHA-256 校验失败，请重新下载".to_string());
    }
    let current_exe = std::env::current_exe().map_err(|e| format!("无法定位当前程序：{e}"))?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| "无法定位程序所在目录".to_string())?
        .to_path_buf();
    let probe = exe_dir.join(format!(".ncnn-update-write-{}", std::process::id()));
    fs::write(&probe, b"ok").map_err(|e| {
        format!("程序所在目录不可写，无法自动更新（请以管理员身份运行或从 Releases 手动下载）：{e}")
    })?;
    let _ = fs::remove_file(&probe);

    let (_canonical_update, _canonical_part, backup_path) = update_staging_paths(&current_exe);
    let script_path = std::env::temp_dir().join(format!(
        "ncnn-vulkan-cc-update-{}.ps1",
        std::process::id()
    ));
    let script = build_update_script(
        &current_exe,
        &update_path,
        &backup_path,
        &script_path,
        std::process::id(),
    );
    let mut script_bytes = Vec::with_capacity(script.len() + 3);
    script_bytes.extend_from_slice(b"\xEF\xBB\xBF");
    script_bytes.extend_from_slice(script.as_bytes());
    fs::write(&script_path, &script_bytes).map_err(|e| format!("写入更新脚本失败：{e}"))?;

    let mut cmd = crate::process::hidden_command("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
        &script_path.to_string_lossy(),
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    if let Err(err) = cmd.spawn() {
        let _ = fs::remove_file(&script_path);
        return Err(format!("启动更新脚本失败：{err}"));
    }
    state.update_snapshot(|snap| {
        snap.phase = "applying".to_string();
        snap.message = "正在退出并应用更新…".to_string();
        snap.error.clear();
    });
    crate::diagnostics::log(format!(
        "gui_update: 已启动替换脚本，准备退出并重启到 {latest_version}"
    ));
    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(900)).await;
        if let Some(state) = app_handle.try_state::<crate::AppState>() {
            crate::lifecycle::prepare_exit(state.inner());
        }
        app_handle.exit(0);
    });
    Ok(latest_version)
}


fn cleanup_update_sidecars(exe: &Path) -> usize {
    let (update, part, backup) = update_staging_paths(exe);
    let mut removed = 0usize;
    for path in [update, part, backup] {
        match fs::remove_file(&path) {
            Ok(()) => removed += 1,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {}
        }
    }
    removed
}


pub fn cleanup_stale_staging() {
    if let Ok(exe) = std::env::current_exe() {
        let removed = cleanup_update_sidecars(&exe);
        if removed > 0 {
            crate::diagnostics::log(format!(
                "gui_update:stale_sidecars_cleaned count={}",
                removed
            ));
        }
    }
}


pub fn snapshot_value(state: &GuiUpdateState) -> Value {
    serde_json::to_value(state.snapshot()).unwrap_or_else(|_| json!({}))
}


#[cfg(test)]
mod tests {
    use super::*;

    fn sample_release_json() -> &'static str {
        r#"{
          "tag_name": "v3.15.0",
          "name": "ncnn vulkan CC 3.15.0",
          "body": "Self-update",
          "html_url": "https://github.com/MagicCheshireMeow/ncnn-vulkan-CC/releases/tag/v3.15.0",
          "published_at": "2026-12-31T08:00:00Z",
          "assets": [
            {"name": "ncnn.vulkan.CC.exe", "size": 7000000, "browser_download_url": "https://github.com/MagicCheshireMeow/ncnn-vulkan-CC/releases/download/v3.15.0/ncnn.vulkan.CC.exe"},
            {"name": "SHA256SUMS.txt", "size": 120, "browser_download_url": "https://github.com/MagicCheshireMeow/ncnn-vulkan-CC/releases/download/v3.15.0/SHA256SUMS.txt"}
          ]
        }"#
    }

    #[test]
    fn version_comparison_handles_prefix_and_numeric_parts() {
        assert!(version_gt("v3.12.0", "3.11.0"));
        assert!(version_gt("3.12.0", "3.11.9"));
        assert!(!version_gt("3.12.0", "3.12.0"));
        assert!(!version_gt("3.11.0", "3.12.0"));
        assert!(version_gt("v3.12.1", "3.12"));
        assert!(!version_gt("", "3.12.0"));
    }

    #[test]
    fn parses_release_json_and_selects_fixed_asset_with_dot_normalization() {
        let release = parse_release_json(sample_release_json()).unwrap();
        assert_eq!(release.tag_name, "v3.15.0");
        let exe = select_exe_asset(&release.assets).unwrap();
        assert_eq!(exe.name, "ncnn.vulkan.CC.exe");
        assert_eq!(exe.size, 7000000);
        let sums = select_sums_asset(&release.assets).unwrap();
        assert_eq!(sums.name, "SHA256SUMS.txt");
        let checked = checked_from_release(release, UpdateSource::GitHub).unwrap();
        assert!(checked.snapshot.has_update);
        assert_eq!(checked.snapshot.latest_version, "3.15.0");
        assert_eq!(checked.snapshot.source, "github");
    }

    #[test]
    fn selects_cnb_fixed_asset_name_with_spaces() {
        let assets = vec![ReleaseAsset {
            name: "ncnn vulkan CC.exe".to_string(),
            browser_download_url: "https://cnb.cool/x".to_string(),
            size: 1,
        }];
        assert_eq!(select_exe_asset(&assets).unwrap().name, "ncnn vulkan CC.exe");
    }

    #[test]
    fn parses_checksum_with_spaces_and_crlf() {
        let text = "# checksums\r\n\
            cf487d6c4ea20d7519321ec0cd7b824717e34ede7eb58ba026f0e4ea1526d18b  ncnn vulkan CC.exe\r\n\
            5dc28d0658fc06ab70d32c914eb15f5b1194b01a220b4f3af4f197beaf8ae8c4 *SHA256SUMS.txt\r\n";
        assert_eq!(
            parse_checksum(text, "ncnn vulkan CC.exe").as_deref(),
            Some("cf487d6c4ea20d7519321ec0cd7b824717e34ede7eb58ba026f0e4ea1526d18b")
        );
        assert_eq!(
            parse_checksum(text, "ncnn.vulkan.CC.exe").as_deref(),
            Some("cf487d6c4ea20d7519321ec0cd7b824717e34ede7eb58ba026f0e4ea1526d18b")
        );
        assert_eq!(parse_checksum("not a checksum", "ncnn vulkan CC.exe"), None);
    }

    #[test]
    fn github_primary_download_order_prefers_github_then_cnb() {
        let release = parse_release_json(sample_release_json()).unwrap();
        let checked = checked_from_release(release, UpdateSource::GitHub).unwrap();
        assert_eq!(
            checked.plan.exe_urls,
            vec![
                "https://github.com/MagicCheshireMeow/ncnn-vulkan-CC/releases/download/v3.15.0/ncnn.vulkan.CC.exe".to_string(),
                "https://cnb.cool/MagicCheshireMeow/ncnn-vulkan-CC/-/releases/download/v3.15.0/ncnn%20vulkan%20CC.exe".to_string(),
            ]
        );
        assert_eq!(checked.plan.sums_urls.len(), 2);
        assert_eq!(
            checked.plan.sums_urls[1],
            "https://cnb.cool/MagicCheshireMeow/ncnn-vulkan-CC/-/releases/download/v3.15.0/SHA256SUMS.txt"
        );
    }

    fn sample_cnb_release_html() -> String {
        let data = json!({
            "props": {
                "pageProps": {
                    "tagName": "v3.13.0",
                    "releasesDetailData": {
                        "release": {
                            "tagRef": "refs/tags/v3.13.0",
                            "title": "ncnn vulkan CC 3.13.0",
                            "body": "CNB release notes",
                            "publishedAt": "2026-12-31T08:16:54Z",
                            "assets": [
                                {"name": "ncnn vulkan CC.exe", "sizeInByte": 7111111},
                                {"name": "SHA256SUMS.txt", "sizeInByte": 120}
                            ]
                        }
                    }
                }
            }
        });
        format!(
            "<!DOCTYPE html><html><body><script id=\"__NEXT_DATA__\" type=\"application/json\">{}</script></body></html>",
            data
        )
    }

    #[test]
    fn parses_cnb_release_html_and_builds_fallback_urls() {
        let html = sample_cnb_release_html();
        let release = parse_cnb_release_html(&html, None).unwrap();
        assert_eq!(release.tag_name, "v3.13.0");
        assert_eq!(release.name, "ncnn vulkan CC 3.13.0");
        let exe = select_exe_asset(&release.assets).unwrap();
        assert_eq!(exe.name, "ncnn vulkan CC.exe");
        assert_eq!(
            exe.browser_download_url,
            "https://cnb.cool/MagicCheshireMeow/ncnn-vulkan-CC/-/releases/download/v3.13.0/ncnn%20vulkan%20CC.exe"
        );
        let checked = checked_from_release(release, UpdateSource::Cnb).unwrap();
        assert_eq!(checked.plan.source, "cnb");
        assert_eq!(
            checked.plan.exe_urls[0],
            "https://cnb.cool/MagicCheshireMeow/ncnn-vulkan-CC/-/releases/download/v3.13.0/ncnn%20vulkan%20CC.exe"
        );
        assert!(checked.plan.exe_urls.contains(
            &"https://github.com/MagicCheshireMeow/ncnn-vulkan-CC/releases/download/v3.13.0/ncnn.vulkan.CC.exe".to_string()
        ));
        assert_eq!(
            checked.plan.sums_urls[1],
            "https://github.com/MagicCheshireMeow/ncnn-vulkan-CC/releases/download/v3.13.0/SHA256SUMS.txt"
        );
    }

    #[test]
    fn extracts_tag_from_cnb_redirect_url() {
        assert_eq!(
            extract_tag_from_release_url("https://cnb.cool/MagicCheshireMeow/ncnn-vulkan-CC/-/releases/tag/v3.12.0"),
            Some("v3.12.0".to_string())
        );
        assert_eq!(
            extract_tag_from_release_url("https://cnb.cool/x/-/releases/tag/v3.12.0%2Bbuild1?x=1"),
            Some("v3.12.0+build1".to_string())
        );
        assert_eq!(extract_tag_from_release_url("https://cnb.cool/x"), None);
    }

    #[test]
    fn update_script_quotes_paths_with_spaces_and_apostrophes() {
        let target = Path::new(r"D:\ncnn vulkan CC\Bob's ncnn vulkan CC.exe");
        let update = Path::new(r"D:\ncnn vulkan CC\Bob's ncnn vulkan CC.exe.update");
        let backup = Path::new(r"D:\ncnn vulkan CC\Bob's ncnn vulkan CC.exe.old");
        let script = Path::new(r"C:\Temp\ncnn-update-42.ps1");
        let text = build_update_script(target, update, backup, script, 1234);
        assert!(text.contains("$target = 'D:\\ncnn vulkan CC\\Bob''s ncnn vulkan CC.exe'"));
        assert!(text.contains("$pidToWait = 1234"));
        assert!(text.contains("Move-Item -LiteralPath $target -Destination $backup -Force"));
        assert!(text.contains("Start-Process -FilePath $target -WorkingDirectory $workDir"));
        assert!(text.contains("Remove-Item -LiteralPath $script"));
    }

    #[test]
    fn percent_encode_path_segment_escapes_spaces() {
        assert_eq!(percent_encode_segment("ncnn vulkan CC.exe"), "ncnn%20vulkan%20CC.exe");
        assert_eq!(percent_encode_segment("v3.12.0"), "v3.12.0");
    }

    #[test]
    fn cleanup_removes_stale_update_sidecars_only() {
        let dir = std::env::temp_dir().join(format!("h3-update-sidecars-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("ncnn vulkan CC.exe");
        let (update, part, backup) = update_staging_paths(&exe);
        std::fs::write(&exe, b"current").unwrap();
        std::fs::write(&update, b"staged").unwrap();
        std::fs::write(&part, b"partial").unwrap();
        std::fs::write(&backup, b"old").unwrap();
        assert_eq!(cleanup_update_sidecars(&exe), 3);
        assert!(exe.is_file());
        assert!(!update.exists() && !part.exists() && !backup.exists());
        assert_eq!(cleanup_update_sidecars(&exe), 0);
        std::fs::remove_dir_all(&dir).ok();
    }
}
