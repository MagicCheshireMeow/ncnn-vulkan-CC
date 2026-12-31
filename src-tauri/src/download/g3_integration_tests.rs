

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use uuid::Uuid;

use super::state::{DownloadTask, FileItem, TaskKind, TaskStatus};
use super::worker::DownloadManager;
use crate::config::store::ConfigStore;
use crate::engine::Engine;

struct StaticServer;

impl StaticServer {
    fn start(files: HashMap<String, Vec<u8>>) -> (String, Arc<AtomicUsize>) {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let requests = Arc::new(AtomicUsize::new(0));
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();
        let counter = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                counter.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let request = String::from_utf8_lossy(&buf).to_string();
                let name = request
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .trim_start_matches('/')
                    .to_string();
                let Some(body) = files.get(&name) else {
                    let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                    continue;
                };

                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(body);
            }
        });
        (format!("http://127.0.0.1:{}/", port), requests)
    }
}

fn temp_root(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("h3-g3-{}-{}", tag, Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn manager(root: &std::path::Path, max: i64) -> Arc<DownloadManager> {
    let store = Arc::new(ConfigStore::new(root.join("config.json")));
    store.save(&json!({"download": {"maxConcurrent": max, "verifySha256": true}}));
    Arc::new(DownloadManager::new(store, None, root.to_path_buf()))
}

async fn wait_status(mgr: &DownloadManager, id: Uuid, want: TaskStatus, secs: u64) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    while std::time::Instant::now() < deadline {
        let got = mgr.tasks.read().unwrap().get(&id).map(|t| t.status);
        if got == Some(want) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test]
async fn d01_real_manager_downloads_small_file() {
    let root = temp_root("d01");
    let body = b"hello G3 integration".to_vec();
    let mut files = HashMap::new();
    files.insert("a.bin".to_string(), body.clone());
    let (base, _) = StaticServer::start(files);
    let mgr = manager(&root, 2);
    let task = DownloadTask::new(
        Uuid::new_v4(), Engine::Video, TaskKind::Models, "a", "v1",
        vec![FileItem {
            name: "a.bin".into(), path: "a.bin".into(),
            url: format!("{}a.bin", base), size: body.len() as u64,
            sha: None, version: None,
        }],
        vec![], false, false,
    );
    let id = task.id;
    mgr.enqueue(task);
    if !wait_status(&mgr, id, TaskStatus::Succeeded, 15).await {
        let t = mgr.tasks.read().unwrap();
        let st = t.get(&id);
        panic!("task did not succeed: status={:?} error={:?}", st.map(|x| x.status), st.map(|x| &x.error));
    }
    let final_path = root.join("models/h3/a.bin");
    assert!(final_path.exists());
    assert_eq!(std::fs::read(&final_path).unwrap(), body);
    assert!(!final_path.with_extension("bin.part").exists());
    std::fs::remove_dir_all(&root).ok();
}


#[tokio::test]
async fn p03_local_http_download_reports_progress_and_succeeds() {
    let root = temp_root("p03-progress");
    let body = vec![0x5Au8; 3 * 1024 * 1024];
    let mut files = HashMap::new();
    files.insert("payload.bin".to_string(), body.clone());
    let (base, _) = StaticServer::start(files);
    let mgr = manager(&root, 2);
    let task = DownloadTask::new(
        Uuid::new_v4(),
        Engine::Video,
        TaskKind::Models,
        "p0-3mb",
        "rev-local",
        vec![FileItem {
            name: "payload.bin".into(),
            path: "payload.bin".into(),
            url: format!("{}payload.bin", base),
            size: body.len() as u64,
            sha: None,
            version: None,
        }],
        vec![],
        false,
        false,
    );
    let id = task.id;
    assert_eq!(task.total, body.len() as u64, "任务 total 必须等于清单 size");
    mgr.enqueue(task);
    assert!(
        wait_status(&mgr, id, TaskStatus::Succeeded, 25).await,
        "3 MiB 下载未进入 succeeded"
    );
    let snapshot = {
        let tasks = mgr.tasks.read().unwrap();
        tasks.get(&id).unwrap().snapshot()
    };
    assert!(snapshot["downloaded"].as_u64().unwrap_or(0) > 0, "进度必须 >0");
    assert_eq!(snapshot["percent"].as_u64().unwrap_or(0), 100);
    assert_eq!(snapshot["status"], "succeeded");
    assert_eq!(
        std::fs::read(root.join("models/h3/payload.bin")).unwrap(),
        body
    );
    assert!(!root.join("models/h3/payload.bin.part").exists());
    std::fs::remove_dir_all(&root).ok();
}


#[tokio::test]
async fn p06_local_http_download_reports_positive_speed() {
    let root = temp_root("p06-speed");
    let body = vec![0x5Au8; 16 * 1024 * 1024];
    let mut files = HashMap::new();
    files.insert("payload.bin".to_string(), body.clone());
    let (base, _) = StaticServer::start(files);
    let mgr = manager(&root, 2);
    let task = DownloadTask::new(
        Uuid::new_v4(),
        Engine::Video,
        TaskKind::Models,
        "p06-speed",
        "rev-local",
        vec![FileItem {
            name: "payload.bin".into(),
            path: "payload.bin".into(),
            url: format!("{}payload.bin", base),
            size: body.len() as u64,
            sha: None,
            version: None,
        }],
        vec![],
        false,
        false,
    );
    let id = task.id;
    mgr.enqueue(task);


    let deadline = std::time::Instant::now() + Duration::from_secs(25);
    let mut positive_samples = 0usize;
    let mut saw_succeeded = false;
    while std::time::Instant::now() < deadline {
        let sample = {
            let tasks = mgr.tasks.read().unwrap();
            tasks.get(&id).map(|t| (t.status, t.speed, t.downloaded)).unwrap()
        };
        if sample.1 > 0 {
            positive_samples += 1;
        }
        if sample.0 == TaskStatus::Succeeded {
            saw_succeeded = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert!(saw_succeeded, "16 MiB 下载未进入 succeeded");
    assert!(
        positive_samples > 0,
        "真实下载过程中必须至少出现一次 speed>0（Python 字节差/时间差语义）"
    );
    let final_speed = {
        let tasks = mgr.tasks.read().unwrap();
        tasks.get(&id).unwrap().speed
    };
    assert!(final_speed >= 0, "速度不得为负");
    std::fs::remove_dir_all(&root).ok();
}


#[tokio::test]
async fn p03_cancel_after_enqueue_is_clean() {
    let root = temp_root("p03-cancel");
    let mgr = manager(&root, 2);
    let task = DownloadTask::new(
        Uuid::new_v4(),
        Engine::Video,
        TaskKind::Models,
        "p0-cancel",
        "rev-local",
        vec![FileItem {
            name: "x.bin".into(),
            path: "x.bin".into(),
            url: "http://127.0.0.1:1/x.bin".into(),
            size: 4096,
            sha: None,
            version: None,
        }],
        vec![],
        false,
        false,
    );
    let id = task.id;
    mgr.enqueue(task);
    assert!(mgr.cancel(id));
    assert!(wait_status(&mgr, id, TaskStatus::Cancelled, 10).await);
    assert_eq!(mgr.active_count(), 0);
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn d11_four_workers_four_files() {
    let root = temp_root("d11");
    let mut files = HashMap::new();
    for i in 0..4 {
        files.insert(format!("f{}.bin", i), format!("content-{}", i).into_bytes());
    }
    let (base, _) = StaticServer::start(files);
    let mgr = manager(&root, 4);
    let mut ids = Vec::new();
    for i in 0..4 {
        let task = DownloadTask::new(
            Uuid::new_v4(), Engine::Video, TaskKind::Models, "m", "v1",
            vec![FileItem {
                name: format!("f{}.bin", i), path: format!("f{}.bin", i),
                url: format!("{}f{}.bin", base, i), size: 9,
                sha: None, version: None,
            }],
            vec![], false, false,
        );
        ids.push(task.id);
        mgr.enqueue(task);
    }
    for id in &ids {
        assert!(wait_status(&mgr, *id, TaskStatus::Succeeded, 20).await, "task {:?} not done", id);
    }
    for i in 0..4 {
        assert_eq!(
            std::fs::read(root.join(format!("models/h3/f{}.bin", i))).unwrap(),
            format!("content-{}", i).into_bytes()
        );
    }
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn d12_concurrency_limit_respected() {
    let root = temp_root("d12");
    let mut files = HashMap::new();
    for i in 0..4 {
        files.insert(format!("c{}.bin", i), vec![i; 512]);
    }
    let (base, _) = StaticServer::start(files);
    let mgr = manager(&root, 1);
    let mut ids = Vec::new();
    for i in 0..4 {
        let task = DownloadTask::new(
            Uuid::new_v4(), Engine::Video, TaskKind::Models, "m", "v1",
            vec![FileItem {
                name: format!("c{}.bin", i), path: format!("c{}.bin", i),
                url: format!("{}c{}.bin", base, i), size: 512,
                sha: None, version: None,
            }],
            vec![], false, false,
        );
        ids.push(task.id);
        mgr.enqueue(task);
    }

    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let mut saw_over = false;
    while std::time::Instant::now() < deadline {

        if mgr.running.load(Ordering::SeqCst) > 1 {
            saw_over = true;
        }
        if ids.iter().all(|id| {
            mgr.tasks.read().unwrap().get(id).map(|t| t.status.is_terminal()).unwrap_or(true)
        }) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!saw_over, "concurrency limit 1 violated");
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn d06_d18_cancel_keeps_part_and_active_count() {
    let root = temp_root("d18");
    let store = Arc::new(ConfigStore::new(root.join("config.json")));
    let mgr = Arc::new(DownloadManager::new(store, None, root.clone()));
    let task = DownloadTask::new(
        Uuid::new_v4(), Engine::Video, TaskKind::Models, "m", "v1",
        vec![FileItem {
            name: "x.bin".into(), path: "x.bin".into(),
            url: "http://127.0.0.1:1/x.bin".into(), size: 100,
            sha: None, version: None,
        }],
        vec![], false, false,
    );
    let id = task.id;

    mgr.tasks.write().unwrap().insert(id, task);
    assert_eq!(mgr.active_count(), 1);
    assert!(mgr.cancel(id));
    assert_eq!(mgr.tasks.read().unwrap().get(&id).unwrap().status, TaskStatus::Cancelled);
    assert_eq!(mgr.active_count(), 0);
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn d07_retry_resumes_from_part_bytes() {
    let root = temp_root("d07");
    let store = Arc::new(ConfigStore::new(root.join("config.json")));
    let mgr = Arc::new(DownloadManager::new(store, None, root.clone()));
    let mut task = DownloadTask::new(
        Uuid::new_v4(), Engine::Video, TaskKind::Models, "m", "v1",
        vec![FileItem {
            name: "x.bin".into(), path: "x.bin".into(),
            url: "http://x".into(), size: 100, sha: None, version: None,
        }],
        vec![], false, false,
    );
    task.status = TaskStatus::Failed;
    task.downloaded = 0;
    task.attempt = 3;
    let id = task.id;
    mgr.tasks.write().unwrap().insert(id, task);
    let part = root.join("models/h3/x.bin.part");
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    std::fs::write(&part, vec![0u8; 42]).unwrap();
    assert!(mgr.retry(id));
    let t = mgr.tasks.read().unwrap();
    let recovered = t.get(&id).unwrap();
    assert_eq!(recovered.status, TaskStatus::Queued);
    assert_eq!(recovered.downloaded, 42);
    assert_eq!(recovered.attempt, 0);
    std::fs::remove_dir_all(&root).ok();
}


#[tokio::test]
#[ignore = "需要外网；3.0.4 403 修复验收用"]
async fn p04_real_modelscope_license_download_succeeds() {
    let root = temp_root("p04-ms-license");
    let mgr = manager(&root, 2);
    let url = "https://www.modelscope.cn/api/v1/models/nihuisyzl/h3-ncnn/repo?Revision=899359548ebc3ed7b0b88b0ede2c16808693837f&FilePath=h3/LICENSE";
    let task = DownloadTask::new(
        Uuid::new_v4(), Engine::Video, TaskKind::Models,
        "p04-ms-license", "899359548ebc", vec![FileItem {
            name: "LICENSE".into(), path: "LICENSE".into(), url: url.into(),
            size: 17604, sha: None, version: None,
        }], vec![], false, false,
    );
    let id = task.id;
    mgr.enqueue(task);
    assert!(
        wait_status(&mgr, id, TaskStatus::Succeeded, 40).await,
        "LICENSE 真实下载未成功: {:?}",
        mgr.tasks.read().unwrap().get(&id).map(|t| (&t.status, &t.error))
    );
    let final_path = root.join("models/h3/LICENSE");
    assert_eq!(std::fs::metadata(&final_path).unwrap().len(), 17604);
    std::fs::remove_dir_all(&root).ok();
}


#[tokio::test]
#[ignore = "需要外网；3.0.4 403 修复验收用"]
async fn p04_real_modelscope_lfs_big_file_starts_with_progress() {
    let root = temp_root("p04-ms-lfs");
    let mgr = manager(&root, 2);
    let url = "https://www.modelscope.cn/api/v1/models/nihuisyzl/h3-ncnn/repo?Revision=899359548ebc3ed7b0b88b0ede2c16808693837f&FilePath=h3/text_encoder/text_encoder.ncnn.bin";
    let task = DownloadTask::new(
        Uuid::new_v4(), Engine::Video, TaskKind::Models,
        "p04-ms-lfs-big", "899359548ebc", vec![FileItem {
            name: "text_encoder.ncnn.bin".into(),
            path: "text_encoder.ncnn.bin".into(),
            url: url.into(), size: 48_760_884_200, sha: None, version: None,
        }], vec![], false, false,
    );
    let id = task.id;
    mgr.enqueue(task);
    let part = root.join("models/h3/text_encoder.ncnn.bin.part");
    let mut written = 0u64;
    for _ in 0..100 {
        written = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        let failed = mgr.tasks.read().unwrap()
            .get(&id).map(|t| t.status == TaskStatus::Failed).unwrap_or(false);
        if written > 0 || failed {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let error = mgr.tasks.read().unwrap()
        .get(&id).map(|t| t.error.clone()).unwrap_or_default();
    mgr.cancel(id);
    assert!(written > 0, "LFS 大文件未产生 .part 进度；error={}", error);
    assert!(!error.contains("403"), "LFS 大文件仍被 CDN 403 拒绝：{}", error);
    std::fs::remove_dir_all(&root).ok();
}


#[tokio::test]
#[ignore = "需要外网；3.0.5 流超时修复验收"]
async fn p05_real_github_zip_completes_without_decoding_error() {
    let root = temp_root("p05-gh-zip");
    let mgr = manager(&root, 2);
    let url = "https://github.com/nihui/h3image-ncnn-vulkan/releases/download/20261118/h3image-ncnn-vulkan-20261118-windows.zip";
    let size = 5_414_650u64;
    let name = "h3image-ncnn-vulkan-20261118-windows.zip";
    let task = DownloadTask::new(
        Uuid::new_v4(), Engine::Image, TaskKind::Program,
        "p05-gh-zip", "20261118", vec![FileItem {
            name: name.into(), path: name.into(), url: url.into(),
            size, sha: None, version: None,
        }], vec![], false, false,
    );
    let id = task.id;
    let id_text = id.to_string();
    mgr.enqueue(task);
    let mut mid_bytes = 0u64;
    let mut mid_percent = 100u32;
    let deadline = std::time::Instant::now() + Duration::from_secs(600);
    while std::time::Instant::now() < deadline {
        let snapshots = mgr.snapshots();
        let snapshot = snapshots.into_iter().find(|t| {
            t.get("id").and_then(Value::as_str) == Some(id_text.as_str())
        });
        let status = snapshot.as_ref().and_then(|t| t.get("status")).and_then(Value::as_str).unwrap_or("");
        let downloaded = snapshot.as_ref().and_then(|t| t.get("downloaded")).and_then(Value::as_u64).unwrap_or(0);
        let error = snapshot.as_ref().and_then(|t| t.get("error")).and_then(Value::as_str).unwrap_or("");
        if status == "succeeded" {
            break;
        }
        if status == "failed" {
            panic!("GitHub zip 下载失败: {}", error);
        }
        if status == "active" && downloaded > 0 && downloaded < size {
            mid_bytes = downloaded;
            mid_percent = snapshot.as_ref()
                .and_then(|t| t.get("percent")).and_then(Value::as_u64).unwrap_or(100) as u32;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    fn contains_file(dir: &std::path::Path, file_name: &str) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else { return false };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && contains_file(&path, file_name) {
                return true;
            }
            if path.file_name().and_then(|n| n.to_str()) == Some(file_name) {
                return true;
            }
        }
        false
    }
    let exe_name = crate::engine::spec_for_key(Engine::Image.key()).exe;
    assert!(contains_file(&root, exe_name), "程序 exe 未解压落盘");
    let task = mgr.tasks.read().unwrap().get(&id).cloned().unwrap();
    assert_eq!(task.status, TaskStatus::Succeeded);
    assert_eq!(task.downloaded, size);
    assert_eq!(task.percent(), 100);
    assert!(!task.error.contains("decoding"), "仍出现解码错误: {}", task.error);
    assert!(mid_bytes > 0 && mid_bytes < size, "未观测到半程进度: {}", mid_bytes);
    assert!(mid_percent < 100, "半程进度提前到 100%: {}", mid_percent);
    std::fs::remove_dir_all(&root).ok();
}


#[tokio::test]
#[ignore = "需要外网；3.0.5 流超时修复验收"]
async fn p05_real_modelscope_lfs_progress_stays_below_100() {
    let root = temp_root("p05-ms-lfs-progress");
    let mgr = manager(&root, 2);
    let url = "https://www.modelscope.cn/api/v1/models/nihuisyzl/h3-ncnn/repo?Revision=899359548ebc3ed7b0b88b0ede2c16808693837f&FilePath=h3/text_encoder/text_encoder.ncnn.bin";
    let size = 48_760_884_200u64;
    let task = DownloadTask::new(
        Uuid::new_v4(), Engine::Video, TaskKind::Models,
        "p05-ms-lfs", "899359548ebc", vec![FileItem {
            name: "text_encoder.ncnn.bin".into(), path: "text_encoder.ncnn.bin".into(),
            url: url.into(), size, sha: None, version: None,
        }], vec![], false, false,
    );
    let id = task.id;
    mgr.enqueue(task);
    let part = root.join("models/h3/text_encoder.ncnn.bin.part");
    let id_text = id.to_string();
    let mut seen = 0u64;
    let mut reported = 0u64;
    let mut percent = 100u32;
    for _ in 0..150 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        seen = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);

        let snapshot = mgr.snapshots().into_iter().find(|t| {
            t.get("id").and_then(Value::as_str) == Some(id_text.as_str())
        });
        if let Some(t) = snapshot {
            reported = t.get("downloaded").and_then(Value::as_u64).unwrap_or(0);
            percent = t.get("percent").and_then(Value::as_u64).unwrap_or(100) as u32;
            if t.get("status").and_then(Value::as_str) == Some("failed") {
                panic!("LFS 下载失败: {}",
                    t.get("error").and_then(Value::as_str).unwrap_or(""));
            }
        }
        if seen > 0 && reported > 0 {
            break;
        }
    }
    assert!(seen > 0, "LFS .part 未增长");
    assert_eq!(reported, seen, "进度不等于磁盘 .part 实际字节");
    assert!(percent < 100, "大文件未完成却显示 100%");
    mgr.cancel(id);
    std::fs::remove_dir_all(&root).ok();
}
