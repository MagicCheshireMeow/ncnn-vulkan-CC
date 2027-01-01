

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use serde_json::{json, Map, Value};

use crate::config::defaults::{deep_merge, default_update_manager_value};
use crate::config::migrate::{
    migrate_download_concurrency, migrate_engines, migrate_github_mirror,
    migrate_window_transparency, pre_convert_window_transparency,
};
use crate::constants::{config_path, CONFIG_TMP_SUFFIX};


pub struct ConfigStore {

    path: PathBuf,

    cache: RwLock<Option<Value>>,
}

impl ConfigStore {

    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            cache: RwLock::new(None),
        }
    }


    pub fn default_path() -> Self {
        Self::new(config_path())
    }


    pub fn path(&self) -> &Path {
        &self.path
    }


    fn read_raw(&self) -> Value {
        match fs::read_to_string(&self.path) {
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(value) if value.is_object() => value,
                _ => Value::Object(Map::new()),
            },
            Err(_) => Value::Object(Map::new()),
        }
    }


    fn write_raw(&self, cfg: &Value) -> io::Result<()> {
        let mut temp = self.path.as_os_str().to_os_string();
        temp.push(CONFIG_TMP_SUFFIX);
        let temp_path = PathBuf::from(temp);

        let text = serde_json::to_string_pretty(cfg)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        fs::write(&temp_path, text.as_bytes())?;
        if let Err(err) = atomic_replace(&temp_path, &self.path) {
            let _ = fs::remove_file(&temp_path);
            return Err(err);
        }
        Ok(())
    }


    fn merged(raw: &Value) -> Value {
        let mut cfg = match raw {
            Value::Object(map) => Value::Object(map.clone()),
            _ => Value::Object(Map::new()),
        };
        let mut existing = cfg
            .get("updateManager")
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));


        if existing.is_object() {
            pre_convert_window_transparency(&mut existing);
        }

        let mut update_manager = deep_merge(&default_update_manager_value(), &existing);
        migrate_engines(&mut update_manager);
        migrate_github_mirror(&mut update_manager);
        migrate_download_concurrency(&mut update_manager);
        migrate_window_transparency(&mut update_manager);

        cfg.as_object_mut()
            .expect("cfg 已确保为对象")
            .insert("updateManager".into(), update_manager);
        cfg
    }


    pub fn load(&self) -> Value {
        let mut guard = self.cache.write().expect("配置 RwLock 被污染");
        if guard.is_none() {
            *guard = Some(Self::merged(&self.read_raw()));
        }
        guard.clone().expect("缓存刚初始化，必然存在")
    }


    pub fn invalidate(&self) {
        *self.cache.write().expect("配置 RwLock 被污染") = None;
    }


    pub fn save(&self, update_manager: &Value) -> Value {

        crate::util::path::invalidate_free_space_cache();
        let mut guard = self.cache.write().expect("配置 RwLock 被污染");
        let mut cfg = Self::merged(&self.read_raw());

        let current = cfg
            .get("updateManager")
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));
        let merged = deep_merge(&current, update_manager);
        cfg.as_object_mut()
            .expect("cfg 已确保为对象")
            .insert("updateManager".into(), merged);


        if let Some(um) = cfg.get_mut("updateManager") {
            migrate_download_concurrency(um);
            migrate_window_transparency(um);
        }

        match self.write_raw(&cfg) {
            Ok(()) => {
                *guard = Some(cfg);
                json!({"ok": true})
            }
            Err(err) => json!({"ok": false, "errors": [format!("保存更新配置失败：{}", err)]}),
        }
    }


    /// 根级配置合并（如前端 saveConfig）：与 save/patch 共用同一把写锁，避免并发覆盖 updateManager。
    pub fn merge_root(&self, source: &Map<String, Value>) -> Value {
        crate::util::path::invalidate_free_space_cache();
        let mut guard = self.cache.write().expect("配置 RwLock 被污染");
        let mut cfg = self.read_raw();
        if let Some(target) = cfg.as_object_mut() {
            for (key, value) in source {
                if key == "updateManager" {
                    continue;
                }
                target.insert(key.clone(), value.clone());
            }
        }
        if let Err(err) = self.write_raw(&cfg) {
            return json!({"ok": false, "errors": [format!("保存配置失败：{}", err)]});
        }
        *guard = Some(Self::merged(&cfg));
        json!({"ok": true, "path": self.path.to_string_lossy().into_owned()})
    }


    pub fn patch(&self, section: &str, key: &str, value: &Value) -> Value {

        crate::util::path::invalidate_free_space_cache();
        let mut guard = self.cache.write().expect("配置 RwLock 被污染");
        let mut cfg = Self::merged(&self.read_raw());

        let node_in_um = cfg
            .get("updateManager")
            .and_then(Value::as_object)
            .and_then(|um| um.get(section))
            .is_some_and(Value::is_object);
        let mut node = if node_in_um {
            cfg["updateManager"][section].clone()
        } else {
            cfg.get(section)
                .filter(|candidate| candidate.is_object())
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new()))
        };

        let parts: Vec<&str> = key.split('.').filter(|part| !part.is_empty()).collect();
        let mut cursor = &mut node;
        for part in parts.iter().take(parts.len().saturating_sub(1)) {
            if !cursor.get(part).is_some_and(Value::is_object) {
                insert_field(cursor, part, Value::Object(Map::new()));
            }
            cursor = cursor
                .get_mut(part)
                .expect("上一步刚确保子对象存在");
        }
        if let Some(last) = parts.last() {
            insert_field(cursor, last, value.clone());
        }

        if node_in_um {
            cfg["updateManager"]
                .as_object_mut()
                .expect("updateManager 已确保为对象")
                .insert(section.to_string(), node);
        } else {
            cfg.as_object_mut()
                .expect("cfg 已确保为对象")
                .insert(section.to_string(), node);
        }

        if let Some(um) = cfg.get_mut("updateManager") {
            migrate_download_concurrency(um);
            migrate_window_transparency(um);
        }

        match self.write_raw(&cfg) {
            Ok(()) => {
                *guard = Some(cfg);
                json!({"ok": true})
            }
            Err(err) => json!({"ok": false, "errors": [format!("保存更新配置失败：{}", err)]}),
        }
    }


    pub fn get(&self, key: &str, default: Value) -> Value {
        let cfg = self.load();
        let parts: Vec<&str> = key.split('.').filter(|part| !part.is_empty()).collect();
        if parts.is_empty() {
            return default;
        }
        let um = cfg
            .get("updateManager")
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));
        let mut node = if um.get(parts[0]).is_some() { um } else { cfg };
        for part in &parts {
            match node.get(part) {
                Some(Value::Null) | None => return default,
                Some(value) => node = value.clone(),
            }
        }
        node
    }
}


fn insert_field(object: &mut Value, key: &str, value: Value) {
    if let Some(map) = object.as_object_mut() {
        map.insert(key.to_string(), value);
    }
}


#[cfg(windows)]
pub(crate) fn atomic_replace(temp: &Path, target: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};

    let temp_wide: Vec<u16> = temp
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let target_wide: Vec<u16> = target
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();


    unsafe {
        MoveFileExW(
            PCWSTR(temp_wide.as_ptr()),
            PCWSTR(target_wide.as_ptr()),
            MOVEFILE_REPLACE_EXISTING,
        )
    }
    .map_err(|err| io::Error::new(io::ErrorKind::Other, err))
}


#[cfg(not(windows))]
pub(crate) fn atomic_replace(temp: &Path, target: &Path) -> io::Result<()> {
    fs::rename(temp, target)
}

#[cfg(test)]
mod tests {
    use super::*;


    const G1_FIXTURES: [(&str, &str); 8] = [

        ("empty", r#"{}"#),

        ("legacy_bool_true", r#"{"updateManager":{"windowTransparency":true}}"#),

        (
            "legacy_enabled_false",
            r#"{"updateManager":{"windowTransparency":{"enabled":false}}}"#,
        ),

        (
            "legacy_program_models",
            r#"{"updateManager":{"program":{"version":"20261127","cliDir":"C:/tools/h3","manualVersion":"","ignoreVersions":[],"snoozeUntil":0,"lastCheck":0,"failBackoff":0,"failCount":0,"keepOldVersions":"all"},"models":{"revision":"rev-1","root":"D:/custom/models/h3","workflows":["t2va","fl2va"],"videoRef":true,"full":false,"installedGroups":{"t2va":true,"fl2va":false,"ref2va":false,"video_ref":false},"ignoreRevisions":[],"snoozeUntil":0,"lastCheck":0,"failBackoff":0,"failCount":0}}}"#,
        ),

        (
            "bad_concurrency",
            r#"{"updateManager":{"download":{"maxConcurrent":99}}}"#,
        ),

        (
            "bad_mirror",
            r#"{"updateManager":{"githubMirror":{"enabled":true,"url":"not-a-url","mode":"weird"}}}"#,
        ),

        (
            "partial_engines_unknown",
            r#"{"updateManager":{"engines":{"image":{"version":"20261118","cliDir":"","modelRoot":"models/h3image","source":"modelscope","program":{"manualVersion":"","ignoreVersions":[],"snoozeUntil":0,"lastCheck":0,"failBackoff":0,"failCount":0,"keepOldVersions":"all"},"models":{"revision":"","selectedGroups":["base"],"installedGroups":{"base":true,"online_conditioning":false},"ignoreRevisions":[],"snoozeUntil":0,"lastCheck":0,"failBackoff":0,"failCount":0}}},"userNote":{"keep":"me"}},"customRootKey":{"nested":[1,2,3]}}"#,
        ),

        ("corrupted_json", r#"{"updateManager":{"source":"modelscope",broken"#),
    ];


    fn g1_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("g1")
    }


    #[test]
    fn g1_fixtures_load_and_emit_canonical_json() {
        let root = g1_dir();
        let fixture_dir = root.join("fixtures");
        let out_dir = root.join("rust");
        fs::create_dir_all(&fixture_dir).expect("可创建 fixture 目录");
        fs::create_dir_all(&out_dir).expect("可创建输出目录");

        for (name, raw_json) in G1_FIXTURES {
            let fixture_path = fixture_dir.join(format!("{}.json", name));
            fs::write(&fixture_path, raw_json.as_bytes()).expect("可写 fixture");

            let store = ConfigStore::new(&fixture_path);
            let loaded = store.load();


            assert!(loaded.is_object(), "{}: 顶层必须是对象", name);
            assert!(loaded.get("updateManager").is_some_and(Value::is_object),
                    "{}: 必须含 updateManager 对象", name);
            let um = &loaded["updateManager"];
            assert!(um.get("source").is_some(), "{}: 必须补 source", name);
            assert!(um.get("engines").is_some_and(Value::is_object),
                    "{}: 必须补 engines", name);
            assert!(um["engines"].get("video").is_some_and(Value::is_object),
                    "{}: 必须补 engines.video", name);
            assert!(um.get("download").is_some_and(Value::is_object),
                    "{}: 必须补 download", name);
            assert!(um.get("windowTransparency").is_some_and(Value::is_object),
                    "{}: 必须补 windowTransparency", name);
            assert!(!um["windowTransparency"].as_object().unwrap().contains_key("enabled"),
                    "{}: enabled 键必须被删除", name);

            let canonical = serde_json::to_string_pretty(&loaded).expect("可序列化");
            fs::write(out_dir.join(format!("{}.json", name)), canonical.as_bytes())
                .expect("可写规范化输出");
        }
    }

    #[test]
    fn g1_key_assertions_match_expected_migrations() {
        let root = g1_dir().join("fixtures");


        let path = root.join("legacy_enabled_false.json");
        fs::create_dir_all(&root).expect("可创建 fixture 目录");
        fs::write(&path, G1_FIXTURES[2].1.as_bytes()).expect("可写 fixture");
        let loaded = ConfigStore::new(&path).load();
        assert_eq!(loaded["updateManager"]["windowTransparency"]["mode"], "off");


        let path = root.join("legacy_program_models.json");
        fs::write(&path, G1_FIXTURES[3].1.as_bytes()).expect("可写 fixture");
        let loaded = ConfigStore::new(&path).load();
        assert_eq!(loaded["updateManager"]["engines"]["video"]["version"], "20261127");
        assert_eq!(loaded["updateManager"]["engines"]["video"]["modelRoot"], "D:/custom/models/h3");
        assert_eq!(loaded["updateManager"]["models"]["root"], "D:/custom/models/h3");
        assert_eq!(loaded["updateManager"]["program"]["version"], "20261127");


        let path = root.join("bad_concurrency.json");
        fs::write(&path, G1_FIXTURES[4].1.as_bytes()).expect("可写 fixture");
        let loaded = ConfigStore::new(&path).load();
        assert_eq!(loaded["updateManager"]["download"]["maxConcurrent"], 4);

        let path = root.join("bad_mirror.json");
        fs::write(&path, G1_FIXTURES[5].1.as_bytes()).expect("可写 fixture");
        let loaded = ConfigStore::new(&path).load();
        assert_eq!(loaded["updateManager"]["githubMirror"]["enabled"], false);
        assert_eq!(loaded["updateManager"]["githubMirror"]["url"], "not-a-url");
        assert_eq!(loaded["updateManager"]["githubMirror"]["mode"], "replace");


        let path = root.join("partial_engines_unknown.json");
        fs::write(&path, G1_FIXTURES[6].1.as_bytes()).expect("可写 fixture");
        let loaded = ConfigStore::new(&path).load();
        assert_eq!(loaded["customRootKey"]["nested"], json!([1, 2, 3]));
        assert_eq!(loaded["updateManager"]["userNote"]["keep"], "me");
        assert_eq!(loaded["updateManager"]["engines"]["image"]["version"], "20261118");


        let path = root.join("corrupted_json.json");
        fs::write(&path, G1_FIXTURES[7].1.as_bytes()).expect("可写 fixture");
        let loaded = ConfigStore::new(&path).load();
        assert_eq!(loaded["updateManager"]["source"], "modelscope");
        assert_eq!(loaded["updateManager"]["windowTransparency"]["mode"], "mica");
    }

    #[test]
    fn load_save_patch_roundtrip_and_idempotence() {
        let dir = std::env::temp_dir().join(format!("h3-config-store-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("可创建临时目录");
        let path = dir.join("ncnn vulkan CC-config.json");
        let _ = fs::remove_file(&path);

        let store = ConfigStore::new(&path);
        let first = store.load();
        assert_eq!(first["updateManager"]["source"], "modelscope");


        let result = store.save(&json!({"download": {"maxConcurrent": 99}, "customKey": 7}));
        assert_eq!(result, json!({"ok": true}));
        let second = store.load();
        assert_eq!(second["updateManager"]["download"]["maxConcurrent"], 4);
        assert_eq!(second["updateManager"]["customKey"], 7);


        let result = store.patch("program", "version", &json!("20261201"));
        assert_eq!(result, json!({"ok": true}));
        assert_eq!(store.get("program.version", json!("")), json!("20261201"));
        assert_eq!(store.get("engines.video.modelRoot", json!("")), json!("models/h3"));
        assert_eq!(store.get("does.not.exist", json!("fallback")), json!("fallback"));


        assert_eq!(store.load(), store.load());
        let text = fs::read_to_string(&path).expect("配置文件存在");
        assert!(text.contains("\n  \"updateManager\""), "必须是 2 空格 pretty JSON");
        assert!(!path.with_file_name(format!(
            "{}{}",
            path.file_name().unwrap().to_string_lossy(),
            CONFIG_TMP_SUFFIX
        )).exists(), "临时文件必须已被原子替换");

        let _ = fs::remove_dir_all(&dir);
    }


    #[test]
    fn merge_root_preserves_update_manager_and_syncs_cache() {
        let dir = std::env::temp_dir().join(format!("h3-config-merge-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("可创建临时目录");
        let path = dir.join("ncnn vulkan CC-config.json");
        let _ = fs::remove_file(&path);
        let store = ConfigStore::new(&path);
        assert_eq!(store.patch("program", "version", &json!("20261231")), json!({"ok": true}));

        let mut source = Map::new();
        source.insert("output".to_string(), json!("D:/out"));
        source.insert("updateManager".to_string(), json!({"source": "evil", "program": {"cliDir": "X"}}));
        let merged = store.merge_root(&source);
        assert_eq!(merged["ok"], json!(true));
        let cfg = store.load();
        assert_eq!(cfg["output"], json!("D:/out"));
        assert_eq!(cfg["updateManager"]["source"], json!("modelscope"));
        assert_eq!(cfg["updateManager"]["program"]["version"], json!("20261231"));
        assert_eq!(cfg["updateManager"]["program"]["cliDir"], json!(""));

        let disk: Value = serde_json::from_str(&fs::read_to_string(&path).expect("配置存在"))
            .expect("配置为合法 JSON");
        assert_eq!(disk["output"], json!("D:/out"));
        assert_eq!(disk["updateManager"]["source"], json!("modelscope"));
        assert_eq!(disk["updateManager"]["program"]["version"], json!("20261231"));
        let _ = fs::remove_dir_all(&dir);
    }


    #[test]
    #[ignore = "性能取证，手动执行"]
    fn bench_shared_store_load() {
        use std::time::Instant;

        let dir = std::env::temp_dir().join(format!("h3-bench-store-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("可创建临时目录");
        let path = dir.join("ncnn vulkan CC-config.json");
        fs::write(&path, br#"{"updateManager":{"source":"modelscope","download":{"maxConcurrent":2}}}"#)
            .expect("可写配置");

        let shared = ConfigStore::new(&path);

        let _ = shared.load();
        let n: u128 = 200;
        let mut acc = 0usize;

        let t0 = Instant::now();
        for _ in 0..n {
            acc += usize::from(ConfigStore::new(&path).load().get("updateManager").is_some());
        }
        let fresh_ns = t0.elapsed().as_nanos();

        let t1 = Instant::now();
        for _ in 0..n {
            acc += usize::from(shared.load().get("updateManager").is_some());
        }
        let shared_ns = t1.elapsed().as_nanos();

        println!(
            "[BENCH-B1] new-per-call load x{}: {} ns ({} ns/次)",
            n, fresh_ns, fresh_ns / n
        );
        println!(
            "[BENCH-B1] shared cached load x{}: {} ns ({} ns/次)",
            n, shared_ns, shared_ns / n
        );
        assert!(acc > 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
