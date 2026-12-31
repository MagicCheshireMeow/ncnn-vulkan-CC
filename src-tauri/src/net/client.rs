

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use crate::util::text;


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetError {

    pub message: String,
}

impl NetError {

    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NetError {}


pub fn describe_reqwest_error(err: &reqwest::Error) -> String {
    if let Some(status) = err.status() {
        return format!("HTTP {}", status.as_u16());
    }
    if err.is_timeout() {
        return "请求超时".to_string();
    }
    if err.is_connect() {
        return format!("网络不可达：{}", err);
    }
    let text = err.to_string();
    if text.is_empty() {
        "请求失败".to_string()
    } else {
        text
    }
}


pub fn parse_content_range(value: &str) -> Option<(u64, u64, u64)> {
    let chars: Vec<char> = value.chars().collect();
    let mut index = 0usize;

    text::skip_space(&chars, &mut index);
    if !text::starts_with_ascii_ci(&chars, index, "bytes") {
        return None;
    }
    index += 5;

    let space_start = index;
    text::skip_space(&chars, &mut index);
    if index == space_start {
        return None;
    }

    let (start, after_start) = text::py_u64(&chars, index)?;
    index = after_start;

    text::skip_space(&chars, &mut index);
    if index >= chars.len() || chars[index] != '-' {
        return None;
    }
    index += 1;
    text::skip_space(&chars, &mut index);

    let (end, after_end) = text::py_u64(&chars, index)?;
    index = after_end;

    text::skip_space(&chars, &mut index);
    if index >= chars.len() || chars[index] != '/' {
        return None;
    }
    index += 1;
    text::skip_space(&chars, &mut index);

    let total = if index < chars.len() && chars[index] == '*' {
        index += 1;
        0
    } else {
        let (value, after_total) = text::py_u64(&chars, index)?;
        index = after_total;
        value
    };

    text::skip_space(&chars, &mut index);
    if index != chars.len() {
        return None;
    }
    Some((start, end, total))
}


pub fn range_header(start: u64) -> Option<String> {
    if start > 0 {
        Some(format!("bytes={}-", start))
    } else {
        None
    }
}


pub trait HttpTransport: Send + Sync {

    fn get_bytes<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(&'a str, &'a str)],
        timeout: Duration,
    ) -> Pin<Box<dyn Future<Output = Result<(u16, Vec<u8>, Vec<(String, String)>), NetError>> + Send + 'a>>;
}


pub struct ReqwestTransport {
    client: reqwest::Client,
}

impl Default for ReqwestTransport {
    fn default() -> Self {
        use std::sync::OnceLock;


        static SHARED_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
        let client = SHARED_CLIENT
            .get_or_init(|| {
                reqwest::Client::builder()
                    .build()
                    .unwrap_or_else(|_| reqwest::Client::new())
            })
            .clone();
        Self { client }
    }
}

impl HttpTransport for ReqwestTransport {
    fn get_bytes<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(&'a str, &'a str)],
        timeout: Duration,
    ) -> Pin<Box<dyn Future<Output = Result<(u16, Vec<u8>, Vec<(String, String)>), NetError>> + Send + 'a>>
    {
        Box::pin(async move {
            let mut request = self.client.get(url).timeout(timeout);


            let has_user_agent = headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"));
            if !has_user_agent {
                request = request.header("User-Agent", crate::constants::user_agent());
            }
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            let response = request.send().await.map_err(|err| {
                NetError::new(describe_reqwest_error(&err))
            })?;
            let status = response.status().as_u16();
            let mut response_headers = Vec::new();
            for (name, value) in response.headers().iter() {
                response_headers.push((
                    name.as_str().to_string(),
                    value.to_str().unwrap_or("").to_string(),
                ));
            }
            let bytes = response.bytes().await.map_err(|err| {
                NetError::new(describe_reqwest_error(&err))
            })?;
            Ok((status, bytes.to_vec(), response_headers))
        })
    }
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetConfig {

    pub timeout: Duration,

    pub max_retries: u32,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(8),
            max_retries: 3,
        }
    }
}

impl NetConfig {

    pub fn from_update_manager(um: &Value) -> Self {
        let mut config = Self::default();
        if let Some(download) = um.get("download").and_then(Value::as_object) {
            if let Some(retries) = download.get("maxRetries").and_then(Value::as_i64) {
                if retries >= 0 {
                    config.max_retries = retries as u32;
                }
            }
        }
        config
    }
}


pub struct NetClient<T: HttpTransport = ReqwestTransport> {

    pub transport: Arc<T>,

    pub config: NetConfig,
}

impl NetClient<ReqwestTransport> {

    pub fn new(config: NetConfig) -> Self {
        Self {
            transport: Arc::new(ReqwestTransport::default()),
            config,
        }
    }
}

impl<T: HttpTransport> NetClient<T> {

    pub fn with_transport(transport: Arc<T>, config: NetConfig) -> Self {
        Self { transport, config }
    }


    pub async fn fetch_json(&self, url: &str) -> Result<Value, NetError> {
        let (status, bytes, _) = self
            .transport
            .get_bytes(url, &[("Accept", "application/json")], self.config.timeout)
            .await?;
        if status >= 400 {
            return Err(NetError::new(format!("HTTP {}", status)));
        }
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim_start_matches('\u{feff}');
        let value: Value = serde_json::from_str(text)
            .map_err(|err| NetError::new(err.to_string()))?;
        if !value.is_object() && !value.is_array() {
            return Err(NetError::new("JSON 顶层类型不正确"));
        }
        Ok(value)
    }


    pub async fn fetch_text(&self, url: &str) -> Result<String, NetError> {
        let (status, bytes, _) = self
            .transport
            .get_bytes(url, &[], self.config.timeout)
            .await?;
        if status >= 400 {
            return Err(NetError::new(format!("HTTP {}", status)));
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }


    pub async fn check_range(&self, url: &str) -> Result<bool, NetError> {
        let (_, _, headers) = self
            .transport
            .get_bytes(url, &[("Range", "bytes=0-0")], self.config.timeout)
            .await?;
        Ok(headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-range")))
    }


    pub fn content_range_of(headers: &[(String, String)]) -> Option<(u64, u64, u64)> {
        headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-range"))
            .and_then(|(_, value)| parse_content_range(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;


    #[test]
    fn parse_content_range_valid_forms() {
        assert_eq!(parse_content_range("bytes 0-0/1000"), Some((0, 0, 1000)));
        assert_eq!(parse_content_range("bytes 100-199/*"), Some((100, 199, 0)));
        assert_eq!(parse_content_range(" BYTES 5 - 10 / 100 "), Some((5, 10, 100)));
        assert_eq!(parse_content_range("bYtEs 0-49/50"), Some((0, 49, 50)));
    }

    #[test]
    fn parse_content_range_invalid_forms() {
        for bad in [
            "",
            "bytes 0-0",
            "bytes 0-0/abc",
            "bytes -1-0/100",
            "0-0/100",
            "bytes 0-0/100 extra",
            "bytes=0-0/100",
            "bytes 0 / 100",
        ] {
            assert_eq!(parse_content_range(bad), None, "必须拒绝: {:?}", bad);
        }
    }


    #[test]
    fn v359_content_range_matches_python_regex() {
        let cases: &[(&str, Option<(u64, u64, u64)>)] = &[
            ("bytes 0-0/1000", Some((0, 0, 1000))),
            ("bytes 100-199/*", Some((100, 199, 0))),
            (" BYTES 5 - 10 / 100 ", Some((5, 10, 100))),
            ("bYtEs 0-49/50", Some((0, 49, 50))),
            ("bytes\t0 - 99 / 100\n", Some((0, 99, 100))),
            ("bytes \u{001c}0-9/10\u{001f}", Some((0, 9, 10))),
            ("bytes \u{00a0}0-9/10\u{00a0}", Some((0, 9, 10))),
            ("bytes 1２-３４/５６", Some((12, 34, 56))),
            ("bytes ٩-٩/٩", Some((9, 9, 9))),
            ("bytes 0-0/000010", Some((0, 0, 10))),
            ("bytes 0-0", None),
            ("bytes 0-0/abc", None),
            ("bytes -1-0/100", None),
            ("0-0/100", None),
            ("bytes 0-0/100 extra", None),
            ("bytes=0-0/100", None),
            ("bytes 0 / 100", None),
            ("", None),
            ("bytes 0-0/", None),
            ("bytes 0-0/*x", None),
        ];
        for (input, expected) in cases {
            assert_eq!(
                parse_content_range(input), *expected,
                "Python 差分不一致: {:?}", input
            );
        }
    }


    #[test]
    fn v359_content_range_u64_overflow_stays_none() {
        for input in [
            "bytes 18446744073709551616-0/10",
            "bytes 0-18446744073709551616/10",
            "bytes 0-0/18446744073709551616",
        ] {
            assert_eq!(parse_content_range(input), None, "溢出必须拒绝: {}", input);
        }
    }

    #[test]
    fn parse_content_range_out_of_range_still_parses() {

        assert_eq!(parse_content_range("bytes 200-100/50"), Some((200, 100, 50)));
        assert_eq!(parse_content_range("bytes 100-199/50"), Some((100, 199, 50)));
    }

    #[test]
    fn range_header_only_for_positive_start() {
        assert_eq!(range_header(0), None);
        assert_eq!(range_header(100), Some("bytes=100-".to_string()));
    }


    struct FakeTransport {
        status: u16,
        body: Vec<u8>,
        headers: Vec<(String, String)>,
        seen: Mutex<Vec<String>>,
    }

    impl HttpTransport for FakeTransport {
        fn get_bytes<'a>(
            &'a self,
            url: &'a str,
            headers: &'a [(&'a str, &'a str)],
            _timeout: Duration,
        ) -> Pin<Box<dyn Future<Output = Result<(u16, Vec<u8>, Vec<(String, String)>), NetError>> + Send + 'a>>
        {
            Box::pin(async move {
                self.seen.lock().unwrap().push(format!("{}|{:?}", url, headers));
                Ok((self.status, self.body.clone(), self.headers.clone()))
            })
        }
    }

    #[tokio::test]
    async fn fetch_json_via_mock_transport() {
        let transport = Arc::new(FakeTransport {
            status: 200,
            body: br#"{"ok":true}"#.to_vec(),
            headers: vec![],
            seen: Mutex::new(vec![]),
        });
        let client = NetClient::with_transport(transport.clone(), NetConfig::default());
        let value = client.fetch_json("https://example.com/api").await.unwrap();
        assert_eq!(value, json!({"ok": true}));
        assert!(transport.seen.lock().unwrap()[0].contains("https://example.com/api"));
    }

    #[tokio::test]
    async fn fetch_json_rejects_non_object_top_level() {
        let transport = Arc::new(FakeTransport {
            status: 200,
            body: b"42".to_vec(),
            headers: vec![],
            seen: Mutex::new(vec![]),
        });
        let client = NetClient::with_transport(transport, NetConfig::default());
        let err = client.fetch_json("https://example.com/api").await.unwrap_err();
        assert_eq!(err.message, "JSON 顶层类型不正确");
    }

    #[tokio::test]
    async fn check_range_trusts_content_range_not_status() {

        let transport = Arc::new(FakeTransport {
            status: 200,
            body: vec![],
            headers: vec![],
            seen: Mutex::new(vec![]),
        });
        let client = NetClient::with_transport(transport.clone(), NetConfig::default());
        assert!(!client.check_range("https://example.com/file").await.unwrap());
        assert!(transport.seen.lock().unwrap()[0].contains("bytes=0-0"));


        let transport = Arc::new(FakeTransport {
            status: 206,
            body: vec![],
            headers: vec![("content-range".to_string(), "bytes 0-0/100".to_string())],
            seen: Mutex::new(vec![]),
        });
        let client = NetClient::with_transport(transport, NetConfig::default());
        assert!(client.check_range("https://example.com/file").await.unwrap());
    }


    #[tokio::test]
    #[ignore = "需要外网；3.0.4 403 取证用"]
    async fn diag_modelscope_headers() {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("reqwest client 构建失败");
        let rev = "899359548ebc3ed7b0b88b0ede2c16808693837f";
        let cases = [
            ("video-license", format!("https://www.modelscope.cn/api/v1/models/nihuisyzl/h3-ncnn/repo?Revision={}&FilePath=h3/LICENSE", rev)),
            ("video-big", format!("https://www.modelscope.cn/api/v1/models/nihuisyzl/h3-ncnn/repo?Revision={}&FilePath=h3/text_encoder/text_encoder.ncnn.bin", rev)),
            ("image-added-tokens", "https://www.modelscope.cn/api/v1/models/nihuisyzl/h3-image-ncnn/repo?Revision=ca66511e5d24430c354c6d2c4295c40c4fb70c8a&FilePath=h3image/processor/added_tokens.txt".to_string()),
        ];
        for (label, url) in cases.clone() {

            let rust_response = client.get(&url)
                .header("Accept", "*/*")
                .header("Range", "bytes=0-0")
                .send().await;
            match rust_response {
                Ok(response) => println!(
                    "[DIAG-RUST] {} status={} final_url={} content_range={:?} location={:?}",
                    label, response.status(), response.url(),
                    response.headers().get("content-range").and_then(|v| v.to_str().ok()),
                    response.headers().get("location").and_then(|v| v.to_str().ok())
                ),
                Err(err) => println!("[DIAG-RUST] {} error={}", label, err),
            }

            let python_response = client.get(&url)
                .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) H3-GUI-UpdateManager/1.0")
                .header("Accept", "*/*")
                .header("Range", "bytes=0-0")
                .send().await;
            match python_response {
                Ok(response) => println!(
                    "[DIAG-PY] {} status={} final_url={} content_range={:?}",
                    label, response.status(), response.url(),
                    response.headers().get("content-range").and_then(|v| v.to_str().ok())
                ),
                Err(err) => println!("[DIAG-PY] {} error={}", label, err),
            }
        }


        let big_url = &cases[1].1;

        let (prepared_url, prepared_headers) =
            crate::download::prepare_request(big_url, None, 0);
        let mut prepared_request = client.get(&prepared_url);
        for (name, value) in &prepared_headers {
            prepared_request = prepared_request.header(name, value);
        }
        match prepared_request.send().await {
            Ok(response) => println!(
                "[DIAG-FIXED] worker prepare_request status={} headers={:?} final_host={}",
                response.status(), prepared_headers, response.url().host_str().unwrap_or("")
            ),
            Err(err) => println!("[DIAG-FIXED] worker prepare_request error={}", err),
        }

        for (label, ua) in [
            ("none", ""),
            ("rust-app", "ncnn-vulkan-CC/3.0.5"),
            ("python-baseline", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) H3-GUI-UpdateManager/1.0"),
            ("plain-mozilla", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)"),
            ("python-urllib", "Python-urllib/3.13"),
        ] {
            let mut request = client.get(big_url)
                .header("Accept", "*/*")
                .header("Range", "bytes=0-0");
            if !ua.is_empty() {
                request = request.header("User-Agent", ua);
            }
            match request.send().await {
                Ok(response) => println!(
                    "[DIAG-UA] ua={} status={} final_host={}",
                    label,
                    response.status(),
                    response.url().host_str().unwrap_or("")
                ),
                Err(err) => println!("[DIAG-UA] ua={} error={}", label, err),
            }
        }
    }

    #[test]
    fn net_config_reads_max_retries() {
        let um = json!({"download": {"maxRetries": 5}});
        let config = NetConfig::from_update_manager(&um);
        assert_eq!(config.max_retries, 5);
        assert_eq!(config.timeout, Duration::from_secs(8));
        let config = NetConfig::from_update_manager(&json!({}));
        assert_eq!(config.max_retries, 3);
    }
}
