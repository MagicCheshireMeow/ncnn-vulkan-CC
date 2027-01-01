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

    let dist = runtime_dir.to_string_lossy().replace('\\', "/");
    let inline = format!("{{\"build\":{{\"frontendDist\":\"{}\"}}}}", dist);
    env::set_var("TAURI_CONFIG", &inline);
    println!("cargo:rustc-env=TAURI_CONFIG={}", inline);
    tauri_build::build();
}
