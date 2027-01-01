

use serde_json::json;

use crate::bootstrap::webview2::{
    force_missing, install_dir_entries_hit, installer_file_name, is_version_dir_name,
    registry_values_hit, WEBVIEW2_CLSID, WEBVIEW2_FORCE_ENV, WEBVIEW2_INSTALLER_NAME,
    WEBVIEW2_INSTALLER_PREFIX, WEBVIEW2_PROMPT_TEXT, WEBVIEW2_REG_PATHS, WEBVIEW2_SILENT_ARGS,
};
use crate::constants::{
    app_dir, config_path, APP_TITLE, BACKDROP_DEFAULT, BACKDROP_MODES, CLI_EXE_NAME, CONFIG_FILE,
    VERSION,
};
use crate::download::extract::safe_zip_entry;
use crate::download::resume::{content_range_from_headers, decide_resume, part_path, DISCARD_MESSAGE};
use crate::download::verify::{mismatch_error, normalize_sha};
use crate::engine::{engine_key, spec_for_key, Engine};
use crate::util::path::{is_safe_relative, normalize_path, safe_join};

fn h(name: &str, value: &str) -> (String, String) {
    (name.to_string(), value.to_string())
}


mod wv2_w1 {
    use super::*;


    #[test]
    fn wv2_w1_official_clsid_exact() {
        assert_eq!(WEBVIEW2_CLSID, "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}");
    }


    #[test]
    fn wv2_w1_three_registry_paths_order() {
        assert_eq!(WEBVIEW2_REG_PATHS.len(), 3);
        assert_eq!(WEBVIEW2_REG_PATHS[0].0, "HKLM");
        assert!(WEBVIEW2_REG_PATHS[0].1.contains("WOW6432Node"));
        assert!(WEBVIEW2_REG_PATHS[1].1.contains("EdgeUpdate"));
        assert!(!WEBVIEW2_REG_PATHS[1].1.contains("WOW6432Node"));
        assert!(WEBVIEW2_REG_PATHS[2].0.starts_with("HKCU"));
    }


    #[test]
    fn wv2_w1_pv_nonempty_hits() {
        assert!(registry_values_hit("123.0.1.2", "", ""));
    }


    #[test]
    fn wv2_w1_name_contains_webview2_ci() {
        assert!(registry_values_hit("", "WEBVIEW2 Runtime", ""));
        assert!(registry_values_hit("", "", "Microsoft WebView2 Runtime"));
    }


    #[test]
    fn wv2_w1_empty_values_never_hit() {
        assert!(!registry_values_hit("", "Edge", "Chromium"));
    }


    #[test]
    fn wv2_w1_install_dir_version_hit() {
        let entries = vec!["Backup".to_string(), "123.4.5.6".to_string()];
        assert!(install_dir_entries_hit(&entries));
    }


    #[test]
    fn wv2_w1_install_dir_no_version() {
        let entries = vec!["Backup".to_string(), "temp".to_string()];
        assert!(!install_dir_entries_hit(&entries));
    }


    #[test]
    fn wv2_w1_version_dir_strict_four_segments() {
        assert!(is_version_dir_name("100.0.118.109"));
        assert!(!is_version_dir_name("100.0.118"));
        assert!(!is_version_dir_name("v100.0.118.109"));
    }


    #[test]
    fn wv2_w1_force_env_only_exact_one() {
        assert_eq!(WEBVIEW2_FORCE_ENV, "H3_FORCE_NO_WEBVIEW2");
        assert!(force_missing(Some("1")));
        assert!(!force_missing(Some("true")));
        assert!(!force_missing(Some("01")));
        assert!(!force_missing(None));
    }


    #[test]
    fn wv2_w1_installer_name_pid_token() {
        let name = installer_file_name(4242, "deadbeef");
        assert!(name.starts_with(WEBVIEW2_INSTALLER_PREFIX));
        assert!(name.contains("4242"));
        assert!(name.contains("deadbeef"));
        assert!(name.ends_with(".exe"));
        assert_eq!(WEBVIEW2_INSTALLER_NAME, "MicrosoftEdgeWebview2Setup.exe");
        assert_eq!(WEBVIEW2_SILENT_ARGS, ["/silent", "/install"]);
    }


    #[test]
    fn wv2_w1_prompt_uses_official_title() {
        assert!(crate::bootstrap::webview2::WEBVIEW2_DIALOG_TITLE.contains(APP_TITLE));
        assert_eq!(WEBVIEW2_PROMPT_TEXT, "未检测到WebView2，程序不可用，请手动指定或下载安装");
        assert_eq!(
            crate::bootstrap::webview2::WEBVIEW2_DIALOG_TITLE,
            "ncnn vulkan CC · WebView2 未安装"
        );
    }
}


mod final_b_resume {
    use super::*;


    #[test]
    fn final_b1_content_range_parse() {
        assert_eq!(
            content_range_from_headers(&[h("Content-Range", "bytes 100-199/1000")]),
            Some((100, 199, 1000))
        );
    }


    #[test]
    fn final_b3_offset_mismatch_discards() {
        let d = decide_resume(100, Some((50, 199, 1000)), 1000);
        assert_eq!(d.start, 0);
        assert!(d.discard_part);
        assert!(d.range_fallback);
        assert_eq!(d.reason, "Range 偏移不符（期望 100，实际 50）");
    }


    #[test]
    fn final_b3_server_ignores_range() {
        let d = decide_resume(100, None, 1000);
        assert!(d.discard_part && d.range_fallback);
        assert_eq!(d.reason, "服务端忽略 Range 请求，将从头下载");
    }


    #[test]
    fn final_b3_total_mismatch_discards() {
        let d = decide_resume(100, Some((100, 199, 999)), 1000);
        assert!(d.discard_part);
        assert!(d.reason.contains("总长不符"));
    }


    #[test]
    fn final_b5_retry_starts_from_part_bytes() {
        let d = decide_resume(100, Some((100, 199, 1000)), 1000);
        assert_eq!(d.start, 100);
        assert!(!d.discard_part && !d.range_fallback);
        assert!(d.reason.is_empty());
    }


    #[test]
    fn final_b6_part_path_suffix() {
        let p = part_path(std::path::Path::new("C:/x/h3-ncnn-vulkan.exe"));
        assert!(p.as_os_str().to_string_lossy().ends_with(".part"));
        assert!(!DISCARD_MESSAGE.is_empty());
    }
}

mod final_c_verify {
    use super::*;


    #[test]
    fn final_c1_normalize_sha_uppercase_and_spaces() {
        assert_eq!(normalize_sha("  ABCDEF01  "), "abcdef01");
        assert_eq!(normalize_sha("0xABCDEF01"), "abcdef01");
    }


    #[test]
    fn final_c6_mismatch_error_has_first_eight() {
        let msg = mismatch_error(
            "abcdef0123456789aaaaaaaa",
            "12345678bbbbbbbbbbbbbbbb",
        );
        assert!(msg.contains("abcdef01"), "{}", msg);
        assert!(msg.contains("12345678"), "{}", msg);
    }
}


mod zipcleanup_z {
    use super::*;


    #[test]
    fn zip_z1_safe_entry_rejects_traversal() {
        assert!(!safe_zip_entry("../evil.exe"));
        assert!(!safe_zip_entry("a/../../b"));
        assert!(!safe_zip_entry("/abs/path"));
        assert!(safe_zip_entry("h3-ncnn-vulkan-20261127/h3-ncnn-vulkan.exe"));
    }


    #[test]
    fn zip_z3_exe_name_constant() {
        assert_eq!(CLI_EXE_NAME, "h3-ncnn-vulkan.exe");
        assert_eq!(CONFIG_FILE, "ncnn vulkan CC-config.json");
    }


    #[test]
    fn zip_z1_safe_join_rejects_parent() {
        assert!(safe_join("C:/root", "../evil").is_err());
        assert!(safe_join("C:/root", "sub/ok.exe").is_ok());
        assert!(!is_safe_relative("../evil"));
    }
}


mod update_u {
    use super::*;


    #[test]
    fn update_u_mirror_url_valid_forms() {
        assert!(crate::config::migrate::validate_github_mirror_url(
            "https://mirror.example.com/"
        ));
        assert!(crate::config::migrate::validate_github_mirror_url(
            "http://127.0.0.1:8080/"
        ));
    }


    #[test]
    fn update_u_mirror_url_invalid_forms() {
        for bad in [
            "https://mirror.example.com/path",
            "https://mirror.example.com",
            "  https://mirror.example.com/",
            "ftp://mirror.example.com/",
        ] {
            assert!(!crate::config::migrate::validate_github_mirror_url(bad), "{}", bad);
        }
    }


    #[test]
    fn update_u_backdrop_mode_normalize() {
        assert_eq!(
            crate::config::migrate::normalize_backdrop_mode(&json!(true)),
            BACKDROP_DEFAULT
        );
        assert_eq!(crate::config::migrate::normalize_backdrop_mode(&json!(false)), "off");
        assert_eq!(
            crate::config::migrate::normalize_backdrop_mode(&json!("  ACRYLIC ")),
            "acrylic"
        );
        assert_eq!(
            crate::config::migrate::normalize_backdrop_mode(&json!("bogus")),
            BACKDROP_DEFAULT
        );
        assert_eq!(BACKDROP_MODES, ["mica", "acrylic", "off"]);
    }


    #[test]
    fn update_u_backdrop_migration_idempotent() {
        let mut um = json!({"windowTransparency": {"mode": "acrylic"}});
        crate::config::migrate::migrate_window_transparency(&mut um);
        let once = um.clone();
        crate::config::migrate::migrate_window_transparency(&mut um);
        assert_eq!(um, once);
    }


    #[test]
    fn update_u_unknown_fields_survive_migration() {
        let mut um = json!({"customKey": {"a": 1}, "githubMirror": {"enabled": false}});
        crate::config::migrate::migrate_github_mirror(&mut um);
        assert_eq!(um["customKey"], json!({"a": 1}));
        assert!(um.get("githubMirror").is_some());
    }


    #[test]
    fn update_u_tag_regex_ci_and_capture() {
        assert_eq!(
            Engine::Video.parse_tag("h3-ncnn-vulkan-20261127-windows.zip"),
            Some("20261127".to_string())
        );
        assert_eq!(
            Engine::Image.parse_tag("h3image-ncnn-vulkan-20260101-windows.zip"),
            Some("20260101".to_string())
        );
    }


    #[test]
    fn update_u_engine_key_and_zip_names() {
        assert_eq!(engine_key("image"), "image");
        assert_eq!(engine_key("magi"), "video");
        assert_eq!(engine_key("unknown"), "video");
        assert_eq!(spec_for_key("video").dir, "h3-ncnn-vulkan-{tag}-windows");
        assert_eq!(
            Engine::Video.zip_name("20261127"),
            "h3-ncnn-vulkan-20261127-windows.zip"
        );
    }


    #[test]
    fn update_u_config_path_single_source() {
        assert_eq!(config_path(), app_dir().join(CONFIG_FILE));
        assert_eq!(VERSION, "3.14.0");
    }


    #[test]
    fn update_u_normalize_path_chinese_spaces() {
        let p = normalize_path("C:/我的 视频/out file.webm");
        let s = p.to_string_lossy();
        assert!(s.contains("我的 视频") && s.contains("out file.webm"), "{}", s);
    }
}


mod verify_d {
    use super::*;


    #[test]
    fn verify_d3_no_shell_true_in_manager() {
        let src = include_str!("../process/manager.rs");
        assert!(!src.contains("shell(true)"), "Rust 进程管理不得启用 shell");
        assert!(!src.contains("Command::new(\"cmd\")"), "不得经 cmd 中转");
    }


    #[test]
    fn verify_d2_stop_idle_is_safe_shape() {
        let src = include_str!("../process/manager.rs");
        assert!(src.contains("pub fn stop(&self) -> Value"));
        assert!(src.contains("pub fn poll_logs(&self) -> Value"));
    }


    #[test]
    fn verify_c5_frontend_self_contained() {

        let html = include_str!("../../../frontend/index.html");
        let scripts = html.matches("<script src=\"http").count();
        let links = html.matches("<link rel=\"stylesheet\" href=\"http").count();
        assert_eq!(scripts + links, 0, "前端不得引用外链脚本/样式");
    }


    #[test]
    fn verify_aa_constants_match_baseline() {
        assert_eq!(APP_TITLE, "ncnn vulkan CC");
        assert_eq!(CLI_EXE_NAME, "h3-ncnn-vulkan.exe");
        assert_eq!(BACKDROP_DEFAULT, "mica");
    }
}


mod independent {

    #[test]
    fn indep_b1_no_evaluate_js() {
        let bridge = include_str!("../../../frontend/app.js");
        assert!(!bridge.contains("evaluate_js"), "Tauri 桥不得使用 evaluate_js");
    }


    #[test]
    fn indep_b2_uses_tauri_invoke() {
        let bridge = include_str!("../../../frontend/app.js");
        assert!(bridge.contains("__TAURI__"));
        assert!(bridge.contains("invoke"));
        assert!(bridge.contains("pywebview.api = apiProxy"), "保留业务 JS 零改动 shim");
    }


    #[test]
    fn indep_e3_config_write_single_writer() {
        let src = include_str!("../config/store.rs");
        assert!(src.contains("save") || src.contains("write"));

        let dl = include_str!("../download/worker.rs");
        assert!(!dl.contains("config_path()"), "下载 worker 不得直接写配置路径");
    }
}
