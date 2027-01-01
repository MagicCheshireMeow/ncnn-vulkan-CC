use std::env;
use std::fs;
use std::path::PathBuf;

/// 只把运行时真正使用的 5 个前端文件交给 Tauri 嵌入，QA/开发脚本不进入 exe。
const RUNTIME_FILES: [&str; 5] = [
    "index.html",
    "app.js",
    "styles.css",
    "assets/pay-qr.svg",
    "assets/app-icon.webp",
];

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let frontend = manifest.join("..").join("frontend");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let runtime_dir = out_dir.join("runtime-frontend");

    for rel in RUNTIME_FILES {
        let src = frontend.join(rel);
        println!("cargo:rerun-if-changed={}", src.display());
        let bytes = fs::read(&src)
            .unwrap_or_else(|error| panic!("读取运行时前端文件失败 {}: {}", src.display(), error));
        let dst = runtime_dir.join(rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)
                .unwrap_or_else(|error| panic!("创建前端 staging 目录失败 {}: {}", parent.display(), error));
        }
        let unchanged = fs::read(&dst).map(|existing| existing == bytes).unwrap_or(false);
        if !unchanged {
            fs::write(&dst, &bytes)
                .unwrap_or_else(|error| panic!("写入前端 staging 文件失败 {}: {}", dst.display(), error));
        }
    }
    println!(
        "cargo:rerun-if-changed={}",
        manifest.join("tauri.conf.json").display()
    );
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");

    // 关键：frontendDist 必须是相对路径（相对 tauri.conf.json 所在目录）。
    // 若传 Windows 绝对路径（如 D:/...），tauri-utils 的 untagged FrontendDist 会把它
    // 解析成 URL（scheme = 盘符字母），导致 Tauri 不嵌入前端资源、WebView2 导航到
    // 无效地址并显示 Edge ERR_FILE_NOT_FOUND（v3.14.0 修订版回归根因）。
    let runtime_abs = runtime_dir
        .canonicalize()
        .unwrap_or_else(|error| panic!("规范化前端 staging 目录失败 {}: {}", runtime_dir.display(), error));
    let manifest_abs = manifest
        .canonicalize()
        .unwrap_or_else(|error| panic!("规范化 manifest 目录失败 {}: {}", manifest.display(), error));
    let rel = runtime_abs.strip_prefix(&manifest_abs).unwrap_or_else(|_| {
        panic!(
            "前端 staging 目录必须位于 src-tauri 内才能生成相对 frontendDist: {}",
            runtime_abs.display()
        )
    });
    let dist = rel
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    if dist.starts_with('/') || dist.as_bytes().get(1) == Some(&b':') {
        panic!("frontendDist 必须为相对路径，当前值: {}", dist);
    }
    let inline = format!("{{\"build\":{{\"frontendDist\":\"{}\"}}}}", dist);
    env::set_var("TAURI_CONFIG", &inline);
    println!("cargo:rustc-env=TAURI_CONFIG={}", inline);
    tauri_build::build();
}
