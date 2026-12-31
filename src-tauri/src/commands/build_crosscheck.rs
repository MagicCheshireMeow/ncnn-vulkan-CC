

use serde_json::{json, Value};

use crate::commands::build::build_video_command;
use crate::net::client::parse_content_range;
use crate::net::mirror::apply_github_mirror;


fn expected_path() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("g1")
        .join("build_expected.json")
}

const EXE: &str = r"C:\ProtableApp\h3-ncnn-vulkan-20261127-windows\h3-ncnn-vulkan.exe";

fn base() -> Value {
    json!({
        "mode": "t2va", "prompts": ["A red teapot slowly rotates."], "sharedPrompt": true,
        "output": "output.webm", "size": "832,480", "frames": 56, "segmentFrames": [],
        "scheduler": 50, "seed": 42, "modelDir": "", "gpu": "", "keyframes": [], "lastImage": "",
        "commonRefAudio": "", "refImages": [], "refVideos": [], "refAudios": [],
        "referenceShortEdge": 2048, "referenceVideoShortEdge": 768, "loras": [],
        "bakeEnabled": false, "bakeModulations": "video", "roughMode": 0, "kvCacheMib": 6144,
        "ramBudget": 0, "vramBudget": 0, "estimateMemory": false,
    })
}

fn with(overrides: &[(&str, Value)]) -> Value {
    let mut cfg = base();
    let map = cfg.as_object_mut().expect("base 是对象");
    for (key, value) in overrides {
        map.insert((*key).to_string(), value.clone());
    }
    cfg
}

fn str_array(value: &Value) -> Vec<String> {
    value
        .as_array()
        .expect("期望数组")
        .iter()
        .map(|item| item.as_str().expect("期望字符串").to_string())
        .collect()
}

#[test]
fn python_exported_baseline_crosscheck() {
    let path = expected_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        eprintln!("[SKIP] Python 基准未生成：{}（先运行 build_crosscheck.py）", path.display());
        return;
    };
    let expected: Value = serde_json::from_str(&text).expect("基准 JSON 合法");


    let b1 = build_video_command(
        &with(&[
            ("prompts", json!(["A red ceramic teapot slowly rotates."])),
            ("size", json!("832,480")),
            ("frames", json!(56)),
            ("output", json!("teapot.webm")),
            ("scheduler", json!(50)),
            ("seed", json!(42)),
            ("gpu", json!("0")),
            ("modelDir", json!("models/h3")),
        ]),
        EXE,
    );
    assert_eq!(b1.args, str_array(&expected["B1_args"]), "B1 argv 与 Python 逐参数一致");
    assert_eq!(b1.errors, str_array(&expected["B1_errors"]), "B1 errors 与 Python 一致");


    let b4 = build_video_command(
        &with(&[
            ("mode", json!("ref2va")),
            ("prompts", json!(["Use <Picture 1> and <Video 1> and <Audio 1>."])),
            ("refImages", json!(["pic1.png", "pic2.jpg"])),
            ("refVideos", json!(["motion.webm"])),
            ("refAudios", json!(["tone.wav"])),
            ("referenceShortEdge", json!(512)),
            ("referenceVideoShortEdge", json!(416)),
            ("loras", json!([
                {"path": "lora_a.safetensors", "scale": "0.7"},
                {"path": "lora_b.safetensors", "scale": "1.2"}
            ])),
        ]),
        EXE,
    );
    assert_eq!(b4.args, str_array(&expected["B4_args"]), "B4 argv 与 Python 逐参数一致");
    assert_eq!(b4.errors, str_array(&expected["B4_errors"]), "B4 errors 与 Python 一致");


    let b7 = build_video_command(
        &with(&[
            ("prompts", json!(["a prompt with spaces  and  tabs"])),
            ("output", json!("C:\\My Videos\\out file.webm")),
            ("modelDir", json!("C:\\models dir\\h3")),
            ("mode", json!("fl2va")),
            ("keyframes", json!(["C:\\img dir\\first frame.png"])),
            ("lastImage", json!("C:\\img dir\\last frame.png")),
            ("segmentFrames", json!(["56"])),
            ("loras", json!([{"path": "C:\\lora dir\\my lora.safetensors", "scale": "0.8"}])),
        ]),
        EXE,
    );
    assert_eq!(b7.args, str_array(&expected["B7_args"]), "B7 argv 与 Python 逐参数一致");
    assert_eq!(b7.preview, expected["B7_preview"].as_str().unwrap(), "B7 preview 与 Python 逐字节一致");


    let original = "https://github.com/nihui/h3-ncnn-vulkan/releases/download/20261127/h3-ncnn-vulkan-20261127-windows.zip";
    let mirror = "https://gh.linkease.net:5443/";
    let cfg_replace = json!({"enabled": true, "url": mirror, "mode": "replace"});
    let cfg_concat = json!({"enabled": true, "url": mirror, "mode": "concat"});
    assert_eq!(
        apply_github_mirror(original, Some(&cfg_replace)),
        expected["mirror_replace"].as_str().unwrap(),
        "replace 结果与 Python 2.2.2 实测逐字一致"
    );
    assert_eq!(
        apply_github_mirror(original, Some(&cfg_concat)),
        expected["mirror_concat"].as_str().unwrap(),
        "concat 结果与 Python 2.2.2 实测逐字一致"
    );


    let cr_cases = [
        "bytes 0-0/1000",
        "bytes 100-199/*",
        " BYTES 5 - 10 / 100 ",
        "bytes 200-100/50",
    ];
    for (index, case) in cr_cases.iter().enumerate() {
        let got = parse_content_range(case);
        assert!(got.is_some(), "Content-Range 合法样例 #{} 解析失败", index);
        let (a, b, t) = got.unwrap();
        assert_eq!(json!([a, b, t]), expected["cr_valid"][index], "Content-Range 合法样例 #{} 一致", index);
    }
    let invalid = ["", "bytes 0-0", "bytes 0-0/abc", "0-0/100", "bytes 0-0/100 extra"];
    for (index, case) in invalid.iter().enumerate() {
        assert_eq!(parse_content_range(*case), None, "Content-Range 非法样例 #{} 必须 None", index);
        assert!(expected["cr_invalid"][index].is_null(), "基准 #{} 应为 null", index);
    }

    println!("[CROSSCHECK] A06/A08 与 Python h3_gui.py 基准全部一致（B1/B4/B7/镜像/Content-Range）");
}
