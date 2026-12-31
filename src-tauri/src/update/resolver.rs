

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{json, Value};

use crate::engine::{engine_key, Engine};


#[derive(Debug, Default)]
pub struct VersionResolver {

    pub warnings: Vec<String>,
}

impl VersionResolver {


    pub fn parse_program_tag(dirpath: &str, engine: &str) -> String {
        if dirpath.is_empty() {
            return "unknown".to_string();
        }
        let key = engine_key(engine);
        let path = Path::new(dirpath);
        let mut base = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let exe_name = key_spec_exe(key);
        if base.eq_ignore_ascii_case(exe_name) {
            base = path
                .parent()
                .and_then(|parent| parent.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
        }
        Engine::from_key(key)
            .parse_tag(&base)
            .unwrap_or_else(|| "unknown".to_string())
    }


    pub fn dominant_revision(files: &[Value]) -> String {
        let mut counter: BTreeMap<String, usize> = BTreeMap::new();
        for item in files {
            let revision = item
                .get("revision")
                .or_else(|| item.get("Revision"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if !revision.is_empty() {
                *counter.entry(revision.to_string()).or_insert(0) += 1;
            }
        }
        if counter.is_empty() {
            return String::new();
        }
        counter
            .into_iter()
            .max_by(|(rev_a, count_a), (rev_b, count_b)| {
                count_a.cmp(count_b).then_with(|| rev_b.cmp(rev_a))
            })
            .map(|(revision, _)| revision)
            .unwrap_or_default()
    }


    pub fn compare_tag(&mut self, a: &str, b: &str) -> i32 {
        let left = a.trim();
        let right = b.trim();
        if left == right {
            return 0;
        }
        if left.is_empty() {
            return -1;
        }
        if right.is_empty() {
            return 1;
        }
        let is_digits = |text: &str| text.len() == 8 && text.chars().all(|c| c.is_ascii_digit());
        if !(is_digits(left) && is_digits(right)) {
            let warning = format!("非标准版本号 {} / {}，已退化为字符串比较", left, right);
            if !self.warnings.contains(&warning) {
                self.warnings.push(warning);
            }
        }
        if left < right {
            -1
        } else {
            1
        }
    }


    pub fn classify_program(
        &mut self,
        local: &str,
        remote: &str,
        ignored: &[String],
        snooze_until: f64,
        now: f64,
    ) -> String {
        let ignored_set: BTreeSet<&str> = ignored.iter().map(String::as_str).collect();
        if local.is_empty() {
            return if remote.is_empty() { "unknown".to_string() } else { "missing".to_string() };
        }
        if local == "unknown" || remote.is_empty() {
            return "unknown".to_string();
        }
        if ignored_set.contains(remote) {
            return "ignored".to_string();
        }
        if now < snooze_until {
            return "snoozed".to_string();
        }
        match self.compare_tag(remote, local) {
            1 => "outdated",
            0 => "latest",
            _ => "local_newer",
        }
        .to_string()
    }


    pub fn classify_model(
        &mut self,
        local_rev: &str,
        remote_rev: &str,
        installed: bool,
        ignored: &[String],
        snooze_until: f64,
        now: f64,
    ) -> String {
        let ignored_set: BTreeSet<&str> = ignored.iter().map(String::as_str).collect();
        if !installed {
            return "missing".to_string();
        }
        if remote_rev.is_empty() {
            return "unknown".to_string();
        }
        if ignored_set.contains(remote_rev) {
            return "ignored".to_string();
        }
        if now < snooze_until {
            return "snoozed".to_string();
        }
        if local_rev.is_empty() {
            return "latest".to_string();
        }
        if local_rev != remote_rev {
            "outdated".to_string()
        } else {
            "latest".to_string()
        }
    }
}


#[derive(Debug, Default)]
pub struct ModelCatalog;


pub type NormalizedFile = Value;

impl ModelCatalog {

    pub fn normalize_file(item: &Value, source: &str, engine: &str) -> Option<NormalizedFile> {
        if !item.is_object() {
            return None;
        }
        let (raw_path, size, sha, revision) = if source == "huggingface" {
            if item.get("type").and_then(Value::as_str).unwrap_or("") != "file" {
                return None;
            }
            let raw_path = item.get("path").and_then(Value::as_str).unwrap_or("").to_string();
            let lfs = item.get("lfs");
            let size = item
                .get("size")
                .cloned()
                .or_else(|| lfs.and_then(|v| v.get("size")).cloned())
                .unwrap_or(json!(0));
            let sha = lfs
                .and_then(|v| v.get("oid"))
                .or_else(|| item.get("oid"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let revision = item.get("revision").and_then(Value::as_str).unwrap_or("").to_string();
            (raw_path, size, sha, revision)
        } else {
            if item.get("Type").and_then(Value::as_str).unwrap_or("") != "blob" {
                return None;
            }
            let raw_path = item.get("Path").and_then(Value::as_str).unwrap_or("").to_string();
            let size = item.get("Size").cloned().unwrap_or(json!(0));
            let sha = item.get("Sha256").and_then(Value::as_str).unwrap_or("").to_string();
            let revision = item.get("Revision").and_then(Value::as_str).unwrap_or("").to_string();
            (raw_path, size, sha, revision)
        };

        let prefix = key_tree_prefix(engine_key(engine));
        if !raw_path.starts_with(prefix) {
            return None;
        }
        let size_int = json_to_i64(&size).max(0);
        let repo_path = raw_path.replace('\\', "/").trim_matches('/').to_string();
        let path = repo_path
            .strip_prefix(prefix)
            .unwrap_or(&repo_path)
            .trim_matches('/')
            .to_string();
        if path.is_empty() {
            return None;
        }
        Some(json!({
            "path": path,
            "repo_path": repo_path,
            "size": size_int,
            "sha": sha,
            "revision": revision,
        }))
    }


    pub fn normalize(files: &[Value], source: &str, engine: &str) -> Vec<Value> {
        files
            .iter()
            .filter_map(|item| Self::normalize_file(item, source, engine))
            .collect()
    }


    pub fn active_groups(workflows: &[String], video_ref: bool, full: bool) -> Vec<String> {
        if full {
            return vec![
                "t2va".to_string(),
                "fl2va".to_string(),
                "ref2va".to_string(),
                "video_ref".to_string(),
            ];
        }
        let workflow_set: BTreeSet<&str> = workflows.iter().map(String::as_str).collect();
        let mut active: Vec<String> = ["t2va", "fl2va", "ref2va"]
            .iter()
            .filter(|w| workflow_set.contains(**w))
            .map(|w| w.to_string())
            .collect();
        if active.iter().any(|g| g == "ref2va") && !active.iter().any(|g| g == "fl2va") {
            active.push("fl2va".to_string());
        }
        if !active.is_empty() && !active.iter().any(|g| g == "t2va") {
            active.insert(0, "t2va".to_string());
        }
        if video_ref && active.iter().any(|g| g == "ref2va") && !active.iter().any(|g| g == "video_ref") {
            active.push("video_ref".to_string());
        }
        active
    }


    pub fn build_engine(files: &[Value], engine: &str, groups: &[String]) -> Vec<Value> {
        let key = engine_key(engine);
        let mut patterns: Vec<&str> = Vec::new();
        for group in groups {
            for pattern in group_patterns(key, group) {
                patterns.push(pattern);
            }
        }
        let mut selected: BTreeMap<String, Value> = BTreeMap::new();
        for item in files {
            let path = item.get("path").and_then(Value::as_str).unwrap_or("");
            if patterns.iter().any(|pattern| fnmatch(path, pattern)) {
                selected.insert(path.to_string(), item.clone());
            }
        }
        selected.into_values().collect()
    }


    pub fn build_video(files: &[Value], workflows: &[String], video_ref: bool, full: bool) -> Vec<Value> {
        let groups = Self::active_groups(workflows, video_ref, full);
        Self::build_engine(files, "video", &groups)
    }


    pub fn estimate_size(selection: &[Value]) -> u64 {
        selection
            .iter()
            .map(|item| item.get("size").map(json_to_u64).unwrap_or(0))
            .sum()
    }


    pub fn install_status_engine(root: &Path, engine: &str, groups: &[String]) -> BTreeMap<String, bool> {
        let key = engine_key(engine);
        let mut result = BTreeMap::new();
        for group in groups {
            let sentinels = group_sentinels(key, group);
            if sentinels.is_empty() {
                result.insert(group.clone(), false);
                continue;
            }
            let all = sentinels.iter().all(|sentinel| {
                if sentinel.contains('*') {

                    glob_any_nonempty(root, sentinel)
                } else {
                    let path = root.join(sentinel);
                    path.is_file() && path.metadata().map(|m| m.len() > 0).unwrap_or(false)
                }
            });
            result.insert(group.clone(), all);
        }
        result
    }


    pub fn install_status_video(root: &Path, workflows: &[String], video_ref: bool, full: bool) -> BTreeMap<String, bool> {
        let mut result = BTreeMap::new();
        for group in Self::active_groups(workflows, video_ref, full) {
            let sentinels = group_sentinels("video", &group);
            let all = sentinels.iter().all(|sentinel| {
                let path = root.join(sentinel);
                path.is_file() && path.metadata().map(|m| m.len() > 0).unwrap_or(false)
            });
            result.insert(group, all);
        }
        result
    }
}


fn json_to_i64(value: &Value) -> i64 {
    match value {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Value::String(s) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

fn json_to_u64(value: &Value) -> u64 {
    json_to_i64(value).max(0) as u64
}


fn fnmatch(name: &str, pattern: &str) -> bool {
    let text = name.as_bytes();
    let pat = pattern.as_bytes();
    let (mut text_index, mut pat_index) = (0usize, 0usize);

    let (mut star_pat, mut star_text) = (usize::MAX, 0usize);
    while text_index < text.len() {
        if pat_index < pat.len()
            && (pat[pat_index] == b'?' || pat[pat_index] == text[text_index])
        {
            text_index += 1;
            pat_index += 1;
        } else if pat_index < pat.len() && pat[pat_index] == b'*' {
            star_pat = pat_index;
            star_text = text_index;
            pat_index += 1;
        } else if star_pat != usize::MAX {

            pat_index = star_pat + 1;
            star_text += 1;
            text_index = star_text;
        } else {
            return false;
        }
    }
    while pat_index < pat.len() && pat[pat_index] == b'*' {
        pat_index += 1;
    }
    pat_index == pat.len()
}


fn glob_any_nonempty(root: &Path, pattern: &str) -> bool {
    let path = Path::new(pattern);
    let parent = path.parent().unwrap_or(Path::new("."));
    let file_pattern = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = root.join(parent);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        fnmatch(&name, &file_pattern)
            && entry.path().is_file()
            && entry.metadata().map(|m| m.len() > 0).unwrap_or(false)
    })
}


fn key_spec_exe(key: &'static str) -> &'static str {
    match key {
        "image" => Engine::Image.spec().exe,
        _ => Engine::Video.spec().exe,
    }
}

fn key_tree_prefix(key: &'static str) -> &'static str {
    match key {
        "image" => Engine::Image.spec().tree_prefix,
        _ => Engine::Video.spec().tree_prefix,
    }
}


fn group_patterns(engine: &'static str, group: &str) -> &'static [&'static str] {
    match (engine, group) {
        ("video", "t2va") => &[
            "LICENSE", "NOTICE", "processor/*", "text_encoder/*",
            "vae/decoder.ncnn.*", "audio_vae/decoder.ncnn.*",
            "transformer/fl2va/transformer-core.ncnn.*",
            "transformer/fl2va/fixed-build/modulations.ncnn.*",
            "transformer/fl2va/fixed-modulations-bf16-steps50-none.bin",
        ],
        ("video", "fl2va") => &[
            "vision/*", "vae/encoder_spatial.ncnn.*",
            "transformer/fl2va/fixed-modulations-bf16-steps50-video.bin",
        ],
        ("video", "ref2va") => &[
            "vision/*", "vae/encoder_spatial.ncnn.*", "audio_vae/encoder.ncnn.*",
            "transformer/ref2va/transformer-core.ncnn.*",
            "transformer/ref2va/fixed-build/modulations.ncnn.*",
            "transformer/ref2va/fixed-modulations-bf16-steps50-both.bin",
        ],
        ("video", "video_ref") => &["vae/encoder_temporal.ncnn.*"],
        ("image", "base") => &[
            "processor/*", "text_encoder/*", "vision/*", "vae/*",
            "transformer/transformer-core.ncnn.*",
            "transformer/fixed-modulations-bf16*.bin",
        ],
        ("image", "online_conditioning") => &["transformer/fixed-build/*"],
        _ => &[],
    }
}


fn group_sentinels(engine: &'static str, group: &str) -> &'static [&'static str] {
    match (engine, group) {
        ("video", "t2va") => &[
            "transformer/fl2va/transformer-core.ncnn.bin",
            "vae/decoder.ncnn.bin",
            "text_encoder/text_encoder.ncnn.bin",
        ],
        ("video", "fl2va") => &["vision/vision_encoder.ncnn.bin", "vae/encoder_spatial.ncnn.bin"],
        ("video", "ref2va") => &[
            "transformer/ref2va/transformer-core.ncnn.bin",
            "audio_vae/encoder.ncnn.bin",
        ],
        ("video", "video_ref") => &["vae/encoder_temporal.ncnn.bin"],
        ("image", "base") => &[
            "transformer/transformer-core.ncnn.bin", "vae/decoder.ncnn.bin",
            "text_encoder/text_encoder.ncnn.bin",
        ],
        ("image", "online_conditioning") => &["transformer/fixed-build/*"],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_program_tag_matches_python() {
        assert_eq!(VersionResolver::parse_program_tag("", "video"), "unknown");
        assert_eq!(
            VersionResolver::parse_program_tag("C:\\tools\\h3-ncnn-vulkan-20261127-windows", "video"),
            "20261127"
        );

        assert_eq!(
            VersionResolver::parse_program_tag("C:\\h3-ncnn-vulkan-20261118-windows\\h3-ncnn-vulkan.exe", "video"),
            "20261118"
        );

        assert_eq!(
            VersionResolver::parse_program_tag("H3-NCNN-VULKAN-20251201-WINDOWS", "video"),
            "20251201"
        );

        assert_eq!(
            VersionResolver::parse_program_tag("C:\\magi2-ncnn-vulkan-20260101-windows", "magi"),
            "unknown"
        );
    }

    #[test]
    fn dominant_revision_most_frequent_then_lexical() {
        let files = json!([
            {"revision": "revB"}, {"Revision": "revA"}, {"revision": "revA"},
            {"revision": "revC"}, {"revision": ""}
        ]);
        let arr = files.as_array().unwrap();
        assert_eq!(VersionResolver::dominant_revision(arr), "revA");
        assert_eq!(VersionResolver::dominant_revision(&[]), "");
    }

    #[test]
    fn compare_tag_and_warning() {
        let mut resolver = VersionResolver::default();
        assert_eq!(resolver.compare_tag("20261127", "20261127"), 0);
        assert_eq!(resolver.compare_tag("20261127", "20261118"), 1);
        assert_eq!(resolver.compare_tag("", "20261118"), -1);
        assert_eq!(resolver.compare_tag("20261118", ""), 1);
        assert_eq!(resolver.compare_tag("abc", "20261118"), 1, "非数字按字典序：abc > 20261118");
        assert!(resolver.warnings.iter().any(|w| w.contains("非标准版本号")));

        let len = resolver.warnings.len();
        resolver.compare_tag("abc", "20261118");
        assert_eq!(resolver.warnings.len(), len);
    }

    #[test]
    fn classify_program_states() {
        let mut resolver = VersionResolver::default();
        let now = 1_700_000_000.0;
        assert_eq!(resolver.classify_program("", "20261127", &[], 0.0, now), "missing");
        assert_eq!(resolver.classify_program("", "", &[], 0.0, now), "unknown");
        assert_eq!(resolver.classify_program("unknown", "20261127", &[], 0.0, now), "unknown");
        assert_eq!(resolver.classify_program("20261118", "20261118", &[], 0.0, now), "latest");
        assert_eq!(resolver.classify_program("20261118", "20261127", &[], 0.0, now), "outdated");
        assert_eq!(resolver.classify_program("20261127", "20261118", &[], 0.0, now), "local_newer");
        assert_eq!(resolver.classify_program("20261118", "20261127", &["20261127".to_string()], 0.0, now), "ignored");
        assert_eq!(resolver.classify_program("20261118", "20261127", &[], now + 100.0, now), "snoozed");
    }

    #[test]
    fn classify_model_states() {
        let mut resolver = VersionResolver::default();
        let now = 1_700_000_000.0;
        assert_eq!(resolver.classify_model("revA", "revB", false, &[], 0.0, now), "missing");
        assert_eq!(resolver.classify_model("revA", "", true, &[], 0.0, now), "unknown");
        assert_eq!(resolver.classify_model("", "revB", true, &[], 0.0, now), "latest");
        assert_eq!(resolver.classify_model("revA", "revB", true, &[], 0.0, now), "outdated");
        assert_eq!(resolver.classify_model("revB", "revB", true, &[], 0.0, now), "latest");
        assert_eq!(resolver.classify_model("revA", "revB", true, &["revB".to_string()], 0.0, now), "ignored");
        assert_eq!(resolver.classify_model("revA", "revB", true, &[], now + 100.0, now), "snoozed");
    }

    #[test]
    fn normalize_modelscope_and_huggingface() {
        let ms = json!({"Data": {"Files": []}});
        let _ = ms;
        let ms_files = json!([
            {"Type": "blob", "Path": "h3/vae/decoder.ncnn.bin", "Size": 100, "Sha256": "abc", "Revision": "rev1"},
            {"Type": "tree", "Path": "h3/vae", "Size": 0},
            {"Type": "blob", "Path": "other/x.bin", "Size": 50}
        ]);
        let normalized = ModelCatalog::normalize(ms_files.as_array().unwrap(), "modelscope", "video");
        assert_eq!(normalized.len(), 1);
        assert_eq!(normalized[0]["path"], "vae/decoder.ncnn.bin");
        assert_eq!(normalized[0]["repo_path"], "h3/vae/decoder.ncnn.bin");
        assert_eq!(normalized[0]["size"], 100);
        assert_eq!(normalized[0]["sha"], "abc");
        assert_eq!(normalized[0]["revision"], "rev1");

        let hf_files = json!([
            {"type": "file", "path": "h3image/transformer/core.bin", "size": 10, "lfs": {"oid": "sha1", "size": 20}},
            {"type": "directory", "path": "h3image/x"}
        ]);
        let normalized = ModelCatalog::normalize(hf_files.as_array().unwrap(), "huggingface", "image");
        assert_eq!(normalized.len(), 1);
        assert_eq!(normalized[0]["path"], "transformer/core.bin");
        assert_eq!(normalized[0]["sha"], "sha1");
        assert_eq!(normalized[0]["size"], 10, "Python: item.size(10) 优先于 lfs.size(20)");
    }

    #[test]
    fn active_groups_chain_rules() {
        assert_eq!(
            ModelCatalog::active_groups(&["ref2va".to_string()], false, false),
            ["t2va", "ref2va", "fl2va"]
        );
        assert_eq!(
            ModelCatalog::active_groups(&["fl2va".to_string()], false, false),
            ["t2va", "fl2va"]
        );
        assert_eq!(
            ModelCatalog::active_groups(&["ref2va".to_string()], true, false),
            ["t2va", "ref2va", "fl2va", "video_ref"]
        );
        assert_eq!(
            ModelCatalog::active_groups(&[], false, true),
            ["t2va", "fl2va", "ref2va", "video_ref"]
        );
    }

    #[test]
    fn build_engine_dedups_shared_files_and_estimates() {
        let files = json!([
            {"path": "vision/vision_encoder.ncnn.bin", "repo_path": "h3/vision/vision_encoder.ncnn.bin", "size": 100},
            {"path": "transformer/fl2va/transformer-core.ncnn.bin", "repo_path": "h3/x", "size": 200},
            {"path": "vae/decoder.ncnn.bin", "repo_path": "h3/y", "size": 50},
            {"path": "unrelated.bin", "repo_path": "h3/z", "size": 999}
        ]);
        let selected = ModelCatalog::build_engine(
            files.as_array().unwrap(),
            "video",
            &["fl2va".to_string(), "t2va".to_string()],
        );

        assert_eq!(selected.len(), 3);
        assert_eq!(ModelCatalog::estimate_size(&selected), 350);
    }


    #[test]
    fn v357_fnmatch_zero_alloc_matches_reference_recursive() {
        fn reference(name: &str, pattern: &str) -> bool {
            let chars: Vec<char> = name.chars().collect();
            let pat: Vec<char> = pattern.chars().collect();
            fn matches(chars: &[char], pat: &[char]) -> bool {
                if pat.is_empty() {
                    return chars.is_empty();
                }
                if pat[0] == '*' {
                    if matches(chars, &pat[1..]) {
                        return true;
                    }
                    return !chars.is_empty() && matches(&chars[1..], pat);
                }
                if !chars.is_empty() && (pat[0] == '?' || pat[0] == chars[0]) {
                    return matches(&chars[1..], &pat[1..]);
                }
                false
            }
            matches(&chars, &pat)
        }
        let names = [
            "LICENSE", "processor/tokenizer.json", "text_encoder/text_encoder.ncnn.bin",
            "vae/decoder.ncnn.bin", "vae/decoder.ncnn.param",
            "transformer/fl2va/transformer-core.ncnn.bin",
            "transformer/fixed-build/modulations.ncnn.bin",
            "transformer/ref2va/fixed-modulations-bf16-steps50-both.bin",
            "摄像头/视频参考.ncnn.bin", "", "a", "ab", "abc",
        ];
        let patterns = [
            "*", "processor/*", "text_encoder/*", "vae/decoder.ncnn.*",
            "transformer/fl2va/transformer-core.ncnn.*",
            "transformer/fixed-modulations-bf16*.bin", "*.bin", "a?c", "abc",
            "无匹配/*", "",
        ];
        for name in names {
            for pattern in patterns {
                assert_eq!(
                    fnmatch(name, pattern),
                    reference(name, pattern),
                    "fnmatch({}, {}) 与参考实现不一致",
                    name,
                    pattern
                );
            }
        }
    }
}
