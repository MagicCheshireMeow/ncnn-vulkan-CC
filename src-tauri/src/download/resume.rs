

use std::path::{Path, PathBuf};

use crate::net::client::{range_header, NetError};
use crate::net::mirror::apply_github_mirror;
use serde_json::Value;

use super::state::CancelToken;


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeDecision {

    pub start: u64,

    pub discard_part: bool,

    pub range_fallback: bool,

    pub reason: String,
}


pub const DISCARD_MESSAGE: &str = "已丢弃损坏的临时文件，将重新下载";


pub fn decide_resume(
    part_size: u64,
    content_range: Option<(u64, u64, u64)>,
    expected_size: u64,
) -> ResumeDecision {
    if part_size == 0 {
        return ResumeDecision {
            start: 0,
            discard_part: false,
            range_fallback: false,
            reason: String::new(),
        };
    }
    let (start, end, total) = match content_range {
        Some(value) => value,
        None => {
            return ResumeDecision {
                start: 0,
                discard_part: true,
                range_fallback: true,
                reason: "服务端忽略 Range 请求，将从头下载".to_string(),
            }
        }
    };

    if start != part_size {
        return ResumeDecision {
            start: 0,
            discard_part: true,
            range_fallback: true,
            reason: format!("Range 偏移不符（期望 {}，实际 {}）", part_size, start),
        };
    }

    if expected_size > 0 && total != 0 && total != expected_size {
        return ResumeDecision {
            start: 0,
            discard_part: true,
            range_fallback: true,
            reason: format!("Content-Range 总长不符（期望 {}，实际 {}）", expected_size, total),
        };
    }

    if end < start {
        return ResumeDecision {
            start: 0,
            discard_part: true,
            range_fallback: true,
            reason: "Content-Range 结束偏移小于起始偏移".to_string(),
        };
    }
    ResumeDecision {
        start,
        discard_part: false,
        range_fallback: false,
        reason: String::new(),
    }
}


pub fn prepare_request(
    original_url: &str,
    config: Option<&Value>,
    start: u64,
) -> (String, Vec<(String, String)>) {
    let url = apply_github_mirror(original_url, config);


    let mut headers = vec![
        ("Accept".to_string(), "*/*".to_string()),
        ("User-Agent".to_string(), crate::constants::user_agent()),
    ];
    if let Some(range) = range_header(start) {
        headers.push(("Range".to_string(), range));
    }
    (url, headers)
}


pub fn log_safe_url(url: &str) -> String {
    let mut result = url.to_string();
    let bytes = url.as_bytes();


    if bytes.len() >= 40 {
        for index in 0..=bytes.len() - 40 {
            let window_bytes = &bytes[index..index + 40];
            if window_bytes.iter().all(|b| b.is_ascii_hexdigit()) {
                let window = &url[index..index + 40];
                let short = format!("{}…", &window[..8]);
                result = result.replacen(window, &short, 1);
                break;
            }
        }
    }
    result
}


pub fn describe_http_failure(
    status: u16,
    file_path: &str,
    original_url: &str,
    final_url: &str,
    response_headers: &[(String, String)],
) -> String {
    let header_value = |name: &str| -> String {
        response_headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
            .unwrap_or_default()
    };
    let redirected = final_url != original_url;
    crate::diagnostics::log(format!(
        "download:http_error status={} file={} url={} final_url={} redirected={} content_type={} server={} request_id={} cdn_auth={} retry_after={} content_length={}",
        status,
        file_path,
        log_safe_url(original_url),
        log_safe_url(final_url),
        redirected,
        header_value("content-type"),
        header_value("server"),
        header_value("x-oss-request-id"),
        header_value("x-oss-cdn-auth"),
        header_value("retry-after"),
        header_value("content-length"),
    ));
    let suffix = if redirected {
        "（请求已重定向到 CDN）"
    } else {
        ""
    };
    match status {
        403 => format!(
            "HTTP 403：服务器拒绝访问{suffix}，文件 {}。请检查下载源是否需要登录，或切换下载源 / 稍后重试。",
            file_path
        ),
        404 => format!("HTTP 404：远端不存在文件 {}，请先重新检查更新。", file_path),
        401 => format!("HTTP 401：下载源需要登录，文件 {}。请切换下载源后重试。", file_path),
        429 => format!("HTTP 429：请求过于频繁，文件 {}。请稍后重试。", file_path),
        408 | 409 | 410 | 416 => format!(
            "HTTP {}：下载请求被拒绝（文件 {}），请重新检查更新或稍后重试。",
            status, file_path
        ),
        400..=499 => format!("HTTP {}：下载被服务器拒绝，文件 {}。请切换下载源或稍后重试。", status, file_path),
        _ => format!("HTTP {}：服务器暂时不可用，文件 {}，请稍后重试。", status, file_path),
    }
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamErrorKind {

    Timeout,

    Decode,

    Compression,

    Connection,

    Other,
}

impl StreamErrorKind {

    pub fn as_str(self) -> &'static str {
        match self {
            StreamErrorKind::Timeout => "timeout",
            StreamErrorKind::Decode => "decode",
            StreamErrorKind::Compression => "compression",
            StreamErrorKind::Connection => "connection",
            StreamErrorKind::Other => "other",
        }
    }
}


pub fn stream_error_chain(err: &(dyn std::error::Error + 'static)) -> String {
    let mut parts = Vec::new();
    let mut current = Some(err);
    while let Some(e) = current {
        parts.push(e.to_string());
        current = e.source();
    }
    parts.join(" <- ")
}


pub fn classify_stream_text(timeout: bool, decode: bool, connect: bool, chain: &str) -> StreamErrorKind {
    let lower = chain.to_ascii_lowercase();
    if timeout {
        return StreamErrorKind::Timeout;
    }
    if lower.contains("gzip") || lower.contains("brotli") || lower.contains("deflate")
        || lower.contains("corrupt deflate") || lower.contains("invalid gzip")
    {
        return StreamErrorKind::Compression;
    }

    if connect || lower.contains("connection reset") || lower.contains("connection closed")
        || lower.contains("incomplete message") || lower.contains("unexpected eof")
    {
        return StreamErrorKind::Connection;
    }
    if decode {
        return StreamErrorKind::Decode;
    }
    StreamErrorKind::Other
}


pub fn classify_stream_error(err: &reqwest::Error) -> StreamErrorKind {
    classify_stream_text(
        err.is_timeout(),
        err.is_decode(),
        err.is_connect(),
        &stream_error_chain(err),
    )
}


pub fn stream_error_message(kind: StreamErrorKind, file_path: &str) -> String {
    match kind {
        StreamErrorKind::Timeout => format!(
            "网络传输超时（文件 {}）。已按已下载的临时文件断点续传；可检查网络或稍后重试。",
            file_path
        ),
        StreamErrorKind::Decode => format!(
            "响应体解码失败（文件 {}）：服务器数据不完整。已自动从断点续传，仍失败请重新检查更新。",
            file_path
        ),
        StreamErrorKind::Compression => format!(
            "服务器返回了不支持的压缩流（文件 {}）。请切换下载源后重试。",
            file_path
        ),
        StreamErrorKind::Connection => format!(
            "网络连接中断（文件 {}）。已自动从断点续传，无需重新下载整个文件。",
            file_path
        ),
        StreamErrorKind::Other => format!("下载失败（文件 {}），请稍后重试。", file_path),
    }
}


pub trait ChunkSink: Send {
    fn write_chunk(&mut self, chunk: &[u8]) -> Result<(), String>;
    fn wrote(&self) -> u64;
}


pub fn pump_chunk_bytes<S: ChunkSink>(
    sink: &mut S,
    bytes: &[u8],
    cancel: &CancelToken,
) -> Result<u64, String> {
    const CHUNK: usize = 64 * 1024;
    for piece in bytes.chunks(CHUNK) {
        if cancel.is_cancelled() {
            return Err("已取消".to_string());
        }
        sink.write_chunk(piece)?;
    }
    Ok(bytes.len() as u64)
}


pub fn fallback_error(decision: &ResumeDecision) -> String {
    if decision.range_fallback {
        format!("{}：{}", DISCARD_MESSAGE, decision.reason)
    } else {
        decision.reason.clone()
    }
}


pub fn part_path(final_path: &Path) -> PathBuf {
    let mut name = final_path.as_os_str().to_os_string();
    name.push(".part");
    PathBuf::from(name)
}


pub fn content_range_from_headers(headers: &[(String, String)]) -> Option<(u64, u64, u64)> {
    crate::net::client::NetClient::<crate::net::client::ReqwestTransport>::content_range_of(headers)
}


pub fn discard(part: &Path) -> Result<(), NetError> {
    match std::fs::remove_file(part) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(NetError::new(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d02_correct_content_range_appends() {
        let d = decide_resume(100, Some((100, 199, 200)), 200);
        assert_eq!(d.start, 100);
        assert!(!d.discard_part);
        assert!(!d.range_fallback);
    }

    #[test]
    fn d03_wrong_offset_discards() {
        let d = decide_resume(100, Some((50, 199, 200)), 200);
        assert_eq!(d.start, 0);
        assert!(d.discard_part);
        assert!(d.range_fallback);
        assert!(d.reason.contains("偏移不符"));
        assert!(fallback_error(&d).starts_with(DISCARD_MESSAGE));
    }

    #[test]
    fn d04_server_ignores_range_discards() {
        let d = decide_resume(100, None, 200);
        assert_eq!(d.start, 0);
        assert!(d.discard_part);
        assert!(d.range_fallback);
        assert!(d.reason.contains("忽略 Range"));
    }

    #[test]
    fn d05_total_mismatch_discards() {
        let d = decide_resume(100, Some((100, 149, 150)), 200);
        assert_eq!(d.start, 0);
        assert!(d.discard_part);
        assert!(d.range_fallback);
    }

    #[test]
    fn d_total_star_is_allowed() {
        let d = decide_resume(100, Some((100, 199, 0)), 200);
        assert_eq!(d.start, 100);
        assert!(!d.discard_part);
    }

    #[test]
    fn d_unknown_expected_skips_total_check() {
        let d = decide_resume(100, Some((100, 199, 999)), 0);
        assert_eq!(d.start, 100);
        assert!(!d.discard_part);
    }

    #[test]
    fn d_fresh_download_no_discard() {
        let d = decide_resume(0, None, 200);
        assert_eq!(d.start, 0);
        assert!(!d.discard_part);
        assert!(!d.range_fallback);
    }

    #[test]
    fn d_prepare_request_mirror_and_range() {

        let cfg = serde_json::json!({"enabled":true,"url":"https://mirror.example/","mode":"replace"});
        let (url, headers) = prepare_request(
            "https://github.com/nihui/h3-ncnn-vulkan/releases/download/x/y.zip",
            Some(&cfg),
            100,
        );
        assert!(url.starts_with("https://mirror.example/"));
        assert!(headers.iter().any(|(k, v)| k == "Range" && v == "bytes=100-"));
        assert!(
            headers.iter().any(|(k, v)| k == "User-Agent" && !v.is_empty()),
            "3.0.4：ModelScope LFS CDN 无 UA 必 403，必须携带 User-Agent"
        );
        let (url0, h0) = prepare_request("https://huggingface.co/x", Some(&cfg), 0);
        assert_eq!(url0, "https://huggingface.co/x");
        assert!(!h0.iter().any(|(k, _)| k == "Range"));
        assert!(h0.iter().any(|(k, _)| k == "User-Agent"));
    }

    #[test]
    fn d_http_failure_is_diagnosable_and_user_readable() {
        let url = "https://www.modelscope.cn/api/v1/models/nihuisyzl/h3-ncnn/repo?Revision=899359548ebc3ed7b0b88b0ede2c16808693837f&FilePath=h3/text_encoder/text_encoder.ncnn.bin";
        let safe = log_safe_url(url);
        assert!(safe.contains("89935954…"), "{}", safe);
        assert!(safe.contains("FilePath=h3/text_encoder/text_encoder.ncnn.bin"), "{}", safe);

        let headers = vec![
            ("content-type".to_string(), "text/html".to_string()),
            ("x-oss-request-id".to_string(), "REQ-42".to_string()),
        ];
        let message = describe_http_failure(403, "h3/text_encoder/text_encoder.ncnn.bin", url,
            "https://cdn-lfs-cn-1.modelscope.cn/prod/lfs-objects/abc", &headers);
        assert!(message.contains("HTTP 403"));
        assert!(message.contains("h3/text_encoder/text_encoder.ncnn.bin"));
        assert!(message.contains("切换下载源"), "{}", message);
        assert!(message.contains("重定向"), "{}", message);
        assert!(describe_http_failure(404, "a.bin", url, url, &[]).contains("远端不存在"));
    }

    #[test]
    fn d_part_path_and_discard() {
        let dir = std::env::temp_dir().join(format!("h3-d-resume-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let final_path = dir.join("a.bin");
        let part = part_path(&final_path);
        std::fs::write(&part, b"abc").unwrap();
        assert!(part.exists());
        discard(&part).unwrap();
        assert!(!part.exists());
        discard(&part).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    struct CountingSink { total: u64 }
    impl ChunkSink for CountingSink {
        fn write_chunk(&mut self, chunk: &[u8]) -> Result<(), String> { self.total += chunk.len() as u64; Ok(()) }
        fn wrote(&self) -> u64 { self.total }
    }

    #[test]
    fn p05_classify_stream_error_kinds() {

        let chain = "error decoding response body <- operation timed out";
        assert_eq!(classify_stream_text(true, true, false, chain), StreamErrorKind::Timeout);
        assert_eq!(classify_stream_text(false, true, false, chain), StreamErrorKind::Decode);
        assert_eq!(
            classify_stream_text(false, true, false, "error decoding response body <- corrupt deflate stream"),
            StreamErrorKind::Compression
        );
        assert_eq!(
            classify_stream_text(false, true, false, "error decoding response body <- connection reset by peer"),
            StreamErrorKind::Connection
        );
        assert_eq!(classify_stream_text(false, false, false, "builder error"), StreamErrorKind::Other);
        assert_eq!(StreamErrorKind::Timeout.as_str(), "timeout");
        assert_eq!(StreamErrorKind::Compression.as_str(), "compression");
    }

    #[test]
    fn p05_stream_error_messages_are_distinct() {
        let timeout = stream_error_message(StreamErrorKind::Timeout, "a.bin");
        let decode = stream_error_message(StreamErrorKind::Decode, "a.bin");
        let compression = stream_error_message(StreamErrorKind::Compression, "a.bin");
        let connection = stream_error_message(StreamErrorKind::Connection, "a.bin");
        assert!(timeout.contains("超时") && timeout.contains("断点续传"));
        assert!(decode.contains("解码失败") && decode.contains("a.bin"));
        assert!(compression.contains("压缩流"));
        assert!(connection.contains("中断") && connection.contains("断点续传"));
        assert_ne!(timeout, decode);
        assert_ne!(decode, compression);
        assert_ne!(compression, connection);
    }

    #[test]
    fn d_streaming_sink_counts_bytes() {
        let mut sink = CountingSink { total: 0 };
        let cancel = CancelToken::new();
        let data = vec![7u8; 200_000];
        assert_eq!(pump_chunk_bytes(&mut sink, &data, &cancel).unwrap(), 200_000);
        assert_eq!(sink.wrote(), 200_000);
        cancel.fire();
        assert!(pump_chunk_bytes(&mut sink, &data, &cancel).is_err());
    }

    #[test]
    fn v3511_log_safe_url_handles_non_ascii_bytes_without_panic() {

        let url = "https://example.com/路径/中文/中文/中文/中文/0123456789abcdef0123456789abcdef01234567";
        let safe = log_safe_url(url);
        assert!(safe.contains('…'));
        assert!(!safe.contains("0123456789abcdef0123456789abcdef01234567"));

        let zh = "https://example.com/镖人/刀马2.wav";
        assert_eq!(log_safe_url(zh), zh);
    }
}
