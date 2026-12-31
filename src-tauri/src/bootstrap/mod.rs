

pub mod webview2;
pub mod win32_progress;


pub fn run() {
    crate::diagnostics::log("bootstrap:enter");
    if let Err(code) = webview2::ensure_webview2() {
        crate::diagnostics::log(format!("bootstrap:exit_with_code={}", code));
        std::process::exit(code);
    }
    crate::diagnostics::log("bootstrap:webview2_ready");
}
