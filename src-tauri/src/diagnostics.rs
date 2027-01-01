

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use chrono::Local;

use crate::constants::{app_dir, VERSION};


pub const STARTUP_LOG_NAME: &str = "h3-v3-startup.log";


pub fn log_path() -> PathBuf {
    for env_name in ["TEMP", "TMP", "TMPDIR"].iter() {
        if let Ok(dir) = std::env::var(env_name) {
            if !dir.trim().is_empty() {
                let path = PathBuf::from(&dir).join(STARTUP_LOG_NAME);
                if path.parent().is_some_and(|p| p.is_dir()) {
                    return path;
                }
            }
        }
    }
    app_dir().join(STARTUP_LOG_NAME)
}


pub fn log(message: impl AsRef<str>) {
    let line = format!(
        "{} [pid={}] {}\n",
        Local::now().format("%Y-%m-%d %H:%M:%S%.3f"),
        std::process::id(),
        message.as_ref()
    );
    let path = log_path();
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
        let _ = file.flush();
    }
}


pub fn log_environment(stage: &str) {
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "<unknown>".to_string());
    let force = std::env::var("H3_FORCE_NO_WEBVIEW2").unwrap_or_default();
    log(format!(
        "{}: version={} exe={} H3_FORCE_NO_WEBVIEW2={}",
        stage, VERSION, exe, force
    ));
}


pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown location>".to_string());
        let payload = info
            .payload()
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| {
                info.payload()
                    .downcast_ref::<&str>()
                    .map(|s| (*s).to_string())
            })
            .unwrap_or_else(|| "<non-string panic payload>".to_string());
        log(format!("PANIC at {}: {}", location, payload));
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_log_name_is_stable() {
        assert_eq!(STARTUP_LOG_NAME, "h3-v3-startup.log");
        assert!(log_path().ends_with(STARTUP_LOG_NAME));
    }

    #[test]
    fn log_is_best_effort() {

        log("unit-test: best effort log");
        assert_eq!(VERSION, "3.14.0");
    }
}
