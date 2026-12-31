

use serde_json::{json, Value};

use crate::update::checker::{human_bytes, make_prompt, scenario_options, should_check, source_fallback_prompt};
use crate::update::resolver::{ModelCatalog, VersionResolver};

fn expected() -> Option<Value> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("g1")
        .join("a07_a14_expected.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

#[test]
fn python_baseline_crosscheck() {
    let Some(expected) = expected() else {
        eprintln!("[SKIP] Python 基准未生成：先运行 a07_a14_verify.py");
        return;
    };


    for (index, raw) in [0_u64, 1023, 1024, 1_234_567, 2_097_152].iter().enumerate() {
        assert_eq!(human_bytes(*raw), expected["human_bytes"][index].as_str().unwrap(),
                   "human_bytes #{}", index);
    }
    assert_eq!(human_bytes(-5_i64), expected["human_bytes"][5].as_str().unwrap());


    let tag_cases = [
        "",
        "C:\\tools\\h3-ncnn-vulkan-20261127-windows",
        "C:\\h3-ncnn-vulkan-20261118-windows\\h3-ncnn-vulkan.exe",
        "H3-NCNN-VULKAN-20251201-WINDOWS",
    ];
    for (index, case) in tag_cases.iter().enumerate() {
        let expected_tag = expected["parse_tag"][index].as_str().unwrap();
        assert_eq!(VersionResolver::parse_program_tag(case, "video"), expected_tag,
                   "parse_program_tag #{}", index);
    }


    let files = json!([
        {"revision": "revB"}, {"Revision": "revA"}, {"revision": "revA"}, {"revision": "revC"}, {"revision": ""}
    ]);
    assert_eq!(VersionResolver::dominant_revision(files.as_array().unwrap()),
               expected["dominant_revision"].as_str().unwrap());


    let mut resolver = VersionResolver::default();
    for (index, (a, b)) in [
        ("20261127", "20261127"), ("20261127", "20261118"), ("", "20261118"),
        ("20261118", ""), ("abc", "20261118"),
    ].iter().enumerate() {
        let got = resolver.compare_tag(a, b);
        assert_eq!(got as i64, expected["compare_tag"][index].as_i64().unwrap(), "compare_tag #{}", index);
    }


    let classify_cases = [
        ("", "20261127", vec![], 0.0),
        ("", "", vec![], 0.0),
        ("unknown", "20261127", vec![], 0.0),
        ("20261118", "20261118", vec![], 0.0),
        ("20261118", "20261127", vec![], 0.0),
        ("20261127", "20261118", vec![], 0.0),
        ("20261118", "20261127", vec!["20261127".to_string()], 0.0),
        ("20261118", "20261127", vec![], f64::INFINITY),
    ];
    for (index, (local, remote, ignored, snooze)) in classify_cases.iter().enumerate() {
        let got = resolver.classify_program(local, remote, ignored, *snooze, 1_700_000_000.0);
        assert_eq!(got, expected["classify_program"][index].as_str().unwrap(), "classify_program #{}", index);
    }


    for (key, expected_obj) in expected["prompt_priority"].as_object().unwrap() {
        let parts: Vec<&str> = key.rsplitn(2, '-').collect();
        let (object_kind, scenario) = (parts[1], parts[0]);
        let prompt = make_prompt(object_kind, scenario, "t", "b", scenario_options(scenario), None);
        assert_eq!(prompt["id"], expected_obj["id"], "prompt id {}", key);
        assert_eq!(prompt["priority"], expected_obj["priority"], "prompt priority {}", key);
    }
    assert_eq!(json!(scenario_options("missing")), expected["options_missing"]);
    assert_eq!(json!(scenario_options("outdated")), expected["options_outdated"]);
    assert_eq!(source_fallback_prompt(), expected["source_fallback"]);


    assert_eq!(json!(ModelCatalog::active_groups(&["ref2va".to_string()], false, false)), expected["active_groups"]["ref2va"]);
    assert_eq!(json!(ModelCatalog::active_groups(&["fl2va".to_string()], false, false)), expected["active_groups"]["fl2va"]);
    assert_eq!(json!(ModelCatalog::active_groups(&["ref2va".to_string()], true, false)), expected["active_groups"]["ref2va_vr"]);
    assert_eq!(json!(ModelCatalog::active_groups(&[], false, true)), expected["active_groups"]["full"]);


    let ms = json!([
        {"Type": "blob", "Path": "h3/vae/decoder.ncnn.bin", "Size": 100, "Sha256": "abc", "Revision": "rev1"},
        {"Type": "tree", "Path": "h3/vae", "Size": 0},
        {"Type": "blob", "Path": "other/x.bin", "Size": 50}
    ]);
    assert_eq!(json!(ModelCatalog::normalize(ms.as_array().unwrap(), "modelscope", "video")), expected["normalize_ms"]);
    let hf = json!([
        {"type": "file", "path": "h3image/transformer/core.bin", "size": 10, "lfs": {"oid": "sha1", "size": 20}},
        {"type": "directory", "path": "h3image/x"}
    ]);
    assert_eq!(json!(ModelCatalog::normalize(hf.as_array().unwrap(), "huggingface", "image")), expected["normalize_hf"]);


    let files = json!([
        {"path": "vision/vision_encoder.ncnn.bin", "repo_path": "h3/vision/vision_encoder.ncnn.bin", "size": 100},
        {"path": "transformer/fl2va/transformer-core.ncnn.bin", "repo_path": "h3/x", "size": 200},
        {"path": "vae/decoder.ncnn.bin", "repo_path": "h3/y", "size": 50},
        {"path": "unrelated.bin", "repo_path": "h3/z", "size": 999}
    ]);
    let selected = ModelCatalog::build_engine(files.as_array().unwrap(), "video", &["fl2va".to_string(), "t2va".to_string()]);
    assert_eq!(selected.len() as i64, expected["build_engine_count"].as_i64().unwrap());
    assert_eq!(ModelCatalog::estimate_size(&selected) as i64, expected["build_engine_estimate"].as_i64().unwrap());


    assert_eq!(should_check(&json!({"autoCheck": true}), "program", false, 1_700_000_000.0), expected["should_check_basic"].as_bool().unwrap());
    assert_eq!(should_check(&json!({"autoCheck": false}), "program", false, 1_700_000_000.0), expected["should_check_autocheck_off"].as_bool().unwrap());

    println!("[CROSSCHECK] A07/A14 与 Python h3_gui.py 基准全部一致");
}
