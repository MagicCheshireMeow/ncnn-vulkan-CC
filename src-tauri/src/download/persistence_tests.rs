

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::persistence::{self, MAX_TERMINAL_TASKS};
use super::resume::part_path;
use super::state::{DownloadTask, FileItem, TaskKind, TaskStatus};
use super::worker::DownloadManager;
use crate::config::store::ConfigStore;
use crate::engine::Engine;

fn temp_root(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("h3-p10-{}-{}", tag, Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn manager(root: &std::path::Path, max: i64) -> Arc<DownloadManager> {
    let store = Arc::new(ConfigStore::new(root.join("config.json")));
    store.save(&json!({"download": {"maxConcurrent": max, "verifySha256": true}}));
    Arc::new(DownloadManager::new(store, None, root.to_path_buf()))
}


fn range_server(files: HashMap<String, Vec<u8>>) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let ranges = Arc::new(AtomicUsize::new(0));
    let counter = ranges.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 8192];
            let size = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..size]).to_string();
            let name = request.split_whitespace().nth(1).unwrap_or("/")
                .trim_start_matches('/').to_string();
            let Some(body) = files.get(&name) else {
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                continue;
            };
            let range = request.lines().find_map(|line| {
                let (k, v) = line.split_once(':')?;
                if k.eq_ignore_ascii_case("range") { Some(v.trim().to_string()) } else { None }
            });
            if let Some(spec) = range {
                counter.fetch_add(1, Ordering::SeqCst);
                let start = spec.strip_prefix("bytes=").and_then(|s| s.split('-').next())
                    .and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                if start >= body.len() {
                    let header = format!(
                        "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(header.as_bytes());
                    continue;
                }
                let chunk = &body[start..];
                let header = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    start, body.len() - 1, body.len(), chunk.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(chunk);
            } else {
                let header = format!(
                    "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(body);
            }
        }
    });
    (format!("http://127.0.0.1:{}/", port), ranges)
}

fn model_task(name: &str, base: &str, size: u64, sha: &str) -> DownloadTask {
    let file_name = format!("{}.bin", name);
    DownloadTask::new(
        Uuid::new_v4(), Engine::Video, TaskKind::Models, name, "v1",
        vec![FileItem {
            name: file_name.clone(), path: file_name.clone(),
            url: format!("{}{}", base, file_name),
            size, sha: Some(sha.into()), version: None,
        }],
        vec![], false, false,
    )
}

async fn wait_status(mgr: &DownloadManager, id: Uuid, want: TaskStatus, secs: u64) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    while std::time::Instant::now() < deadline {
        if mgr.tasks.read().unwrap().get(&id).map(|t| t.status) == Some(want) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test]
async fn p10_restore_active_and_queued_tasks_resume_from_disk_bytes() {
    let root = temp_root("resume");
    let body: Vec<u8> = (0..4096u32).map(|i| (i % 251) as u8).collect();
    let sha = format!("{:x}", Sha256::digest(&body));
    let mut files = HashMap::new();
    files.insert("a.bin".to_string(), body.clone());
    files.insert("b.bin".to_string(), body.clone());
    let (base, ranges) = range_server(files);

    let first = manager(&root, 1);
    let a = model_task("a", &base, body.len() as u64, &sha);
    let b = model_task("b", &base, body.len() as u64, &sha);
    let (a_id, b_id) = (a.id, b.id);


    let dir = root.join("models/h3");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(part_path(&dir.join("a.bin")), &body[..1024]).unwrap();
    {
        let mut tasks = first.tasks.write().unwrap();
        let mut a = a;
        a.status = TaskStatus::Active;
        a.downloaded = 1024;
        tasks.insert(a_id, a);
        tasks.insert(b_id, b);
    }
    first.persist_now();
    assert!(persistence::file_path(&root).exists());


    let second = manager(&root, 1);

    let restored = second.restore_tasks_no_pump();
    assert_eq!(restored, 2, "活动任务与 Queued 任务都应恢复");
    {
        let tasks = second.tasks.read().unwrap();
        assert_eq!(tasks.get(&a_id).unwrap().status, TaskStatus::Queued);
        assert_eq!(tasks.get(&a_id).unwrap().downloaded, 1024, "downloaded 必须按磁盘 .part 重算");
        assert_eq!(tasks.get(&a_id).unwrap().attempt, 0, "恢复等同重试，attempt 归零");
        assert!(!tasks.get(&a_id).unwrap().cancel.is_cancelled(), "CancelToken 必须新建");
        assert_eq!(tasks.get(&b_id).unwrap().status, TaskStatus::Queued);
        assert_eq!(tasks.get(&b_id).unwrap().downloaded, 0);
    }
    second.pump();

    for id in [a_id, b_id] {
        assert!(wait_status(&second, id, TaskStatus::Succeeded, 20).await, "恢复任务应继续下载到成功");
    }
    assert!(ranges.load(Ordering::SeqCst) >= 1, "A 必须从 1024 字节处发 Range 续传");
    for name in ["a.bin", "b.bin"] {
        let final_path = dir.join(name);
        assert_eq!(std::fs::read(&final_path).unwrap(), body, "SHA256 校验通过且字节完整");
    }
    assert!(!part_path(&dir.join("a.bin")).exists());
}

#[tokio::test]
async fn p10_terminal_tasks_are_kept_as_history_but_not_queued() {
    let root = temp_root("terminal");
    let first = manager(&root, 1);
    {
        let mut tasks = first.tasks.write().unwrap();
        for _ in 0..(MAX_TERMINAL_TASKS + 10) {
            let mut t = DownloadTask::new(
                Uuid::new_v4(), Engine::Video, TaskKind::Models, "h", "v1",
                vec![FileItem {
                    name: "x.bin".into(), path: "x.bin".into(), url: "http://127.0.0.1/x".into(),
                    size: 10, sha: None, version: None,
                }], vec![], false, false,
            );
            assert!(t.succeed());
            tasks.insert(t.id, t);
        }
    }
    first.persist_now();
    let second = manager(&root, 1);
    assert_eq!(second.restore_tasks(), 0, "终态任务不得重新入队");
    assert_eq!(second.tasks.read().unwrap().len(), MAX_TERMINAL_TASKS, "历史应裁剪到 50 条");
    let (stored, skipped) = persistence::load_tasks(&root).unwrap();
    assert_eq!(stored.len(), MAX_TERMINAL_TASKS);
    assert_eq!(skipped, 0);
    assert!(stored.iter().all(|t| t.status.is_terminal()));
}

#[tokio::test]
async fn p10_corrupt_tasks_file_is_ignored_and_rebuilt() {
    let root = temp_root("corrupt");
    let path = persistence::file_path(&root);
    std::fs::write(&path, b"{not json at all").unwrap();
    let mgr = manager(&root, 1);
    assert_eq!(mgr.restore_tasks(), 0, "损坏文件不能导致启动失败或恢复任务");
    assert!(mgr.tasks.read().unwrap().is_empty());
    let text = std::fs::read_to_string(&path).unwrap();
    let doc: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(doc["version"], 1);
    assert_eq!(doc["tasks"].as_array().unwrap().len(), 0, "损坏文件应重建为空清单");
}

#[tokio::test]
async fn p10_clear_finished_removes_persisted_records() {
    let root = temp_root("clear");
    let mgr = manager(&root, 1);
    let mut t = DownloadTask::new(
        Uuid::new_v4(), Engine::Video, TaskKind::Models, "done", "v1",
        vec![FileItem {
            name: "d.bin".into(), path: "d.bin".into(), url: "http://127.0.0.1/d".into(),
            size: 1, sha: None, version: None,
        }], vec![], false, false,
    );
    assert!(t.succeed());
    mgr.tasks.write().unwrap().insert(t.id, t);
    mgr.persist_now();
    assert_eq!(mgr.clear_finished(), 1);
    let (stored, _) = persistence::load_tasks(&root).unwrap();
    assert!(stored.is_empty(), "clearFinishedDownloads 必须同步删持久化记录");
}

#[tokio::test]
async fn p10_persist_file_is_independent_from_config_schema() {
    let root = temp_root("separate");
    let mgr = manager(&root, 1);
    let t = DownloadTask::new(
        Uuid::new_v4(), Engine::Video, TaskKind::Program, "p", "v1", vec![], vec![], false, false,
    );
    mgr.tasks.write().unwrap().insert(t.id, t);
    mgr.persist_now();
    let cfg_text = std::fs::read_to_string(root.join("config.json")).unwrap();
    assert!(!cfg_text.contains("download-tasks"), "任务不得塞进配置 schema");
    assert!(persistence::file_path(&root).exists());
    assert!(!std::fs::read_to_string(persistence::file_path(&root)).unwrap().is_empty());
}


fn manager_with_guard(
    root: &std::path::Path,
    guard: Arc<crate::lifecycle::CloseGuardState>,
) -> Arc<DownloadManager> {
    let store = Arc::new(ConfigStore::new(root.join("config.json")));
    store.save(&json!({"download": {"maxConcurrent": 1, "verifySha256": true}}));
    Arc::new(
        DownloadManager::new(store, None, root.to_path_buf())
            .with_busy_guard(guard),
    )
}


#[tokio::test]
async fn p12_pause_keeps_part_and_retry_resumes_from_disk() {
    let root = temp_root("pause");
    let body: Vec<u8> = (0..8192u32).map(|i| (i % 251) as u8).collect();
    let sha = format!("{:x}", Sha256::digest(&body));
    let mut files = HashMap::new();
    files.insert("p.bin".to_string(), body.clone());
    let (base, ranges) = range_server(files);

    let mgr = manager(&root, 1);
    let t = model_task("p", &base, body.len() as u64, &sha);
    let id = t.id;

    let dir = root.join("models/h3");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(part_path(&dir.join("p.bin")), &body[..1024]).unwrap();
    {
        let mut tasks = mgr.tasks.write().unwrap();
        let mut t = t;
        t.begin();
        t.downloaded = 1024;
        tasks.insert(id, t);
    }
    mgr.persist_now();


    assert!(mgr.cancel(id), "pause 应返回 ok");
    assert_eq!(mgr.tasks.read().unwrap().get(&id).unwrap().status, TaskStatus::Cancelled);
    assert_eq!(
        std::fs::metadata(part_path(&dir.join("p.bin"))).unwrap().len(),
        1024,
        "暂停必须保留 .part 全部字节（与彻底删除的对照点）"
    );
    let (stored, _) = persistence::load_tasks(&root).unwrap();
    assert_eq!(
        stored.iter().find(|x| x.id == id).unwrap().status.as_str(),
        "cancelled",
        "暂停状态须同步落盘"
    );


    assert!(mgr.retry(id));
    assert!(wait_status(&mgr, id, TaskStatus::Succeeded, 20).await, "续传应到成功");
    assert!(ranges.load(Ordering::SeqCst) >= 1, "retry 必须从 1024 字节处 Range 续传");
    assert_eq!(std::fs::read(dir.join("p.bin")).unwrap(), body, "SHA256 校验后字节完整");
    assert!(!part_path(&dir.join("p.bin")).exists(), "成功后 .part 应 finalize");
}


#[tokio::test]
async fn p12_delete_removes_task_part_and_persist_but_keeps_finalized() {
    let root = temp_root("delete");
    let guard = Arc::new(crate::lifecycle::CloseGuardState::default());
    let mgr = manager_with_guard(&root, guard.clone());
    let dir = root.join("models/h3");
    std::fs::create_dir_all(&dir).unwrap();


    let unfinished = dir.join("unfinished.bin");
    let finalized = dir.join("finalized.bin");
    std::fs::write(part_path(&unfinished), vec![9u8; 1234]).unwrap();
    std::fs::write(&finalized, vec![7u8; 2048]).unwrap();

    let t = DownloadTask::new(
        Uuid::new_v4(), Engine::Video, TaskKind::Models, "del", "v1",
        vec![
            FileItem {
                name: "unfinished.bin".into(), path: "unfinished.bin".into(),
                url: "http://127.0.0.1/u".into(), size: 4096, sha: None, version: None,
            },
            FileItem {
                name: "finalized.bin".into(), path: "finalized.bin".into(),
                url: "http://127.0.0.1/f".into(), size: 2048, sha: None, version: None,
            },
        ],
        vec![], false, false,
    );
    let id = t.id;
    mgr.tasks.write().unwrap().insert(id, t);
    mgr.persist_now();
    mgr.sync_busy_state_for_test();
    assert!(guard.is_busy(), "删除前活动任务应让关闭守卫 busy");

    let result = mgr.delete_task(id).expect("删除应成功");
    assert_eq!(result.parts_removed, 1, "只删未完成文件的 1 个 .part");
    assert_eq!(result.bytes_freed, 1234, "释放字节 = 已删 .part 大小");

    assert!(!mgr.tasks.read().unwrap().contains_key(&id), "任务记录须从内存移除");
    assert!(!part_path(&unfinished).exists(), "未完成任务的 .part 必须真删");
    assert!(finalized.exists(), "已 finalize 的 final 文件绝不能删");
    assert_eq!(std::fs::read(&finalized).unwrap(), vec![7u8; 2048], "final 文件内容不变");

    let (stored, _) = persistence::load_tasks(&root).unwrap();
    assert!(!stored.iter().any(|x| x.id == id), "tasks.json 须同步移除该任务");
    assert!(!guard.is_busy(), "删除后 busy 必须清除");
}


#[tokio::test]
async fn p12_delete_rejects_path_traversal() {
    let root = temp_root("traversal");
    let mgr = manager(&root, 1);
    let outside = root.parent().unwrap().join("h3-p12-outside-should-not-delete.part");
    std::fs::write(&outside, b"keep").unwrap();

    let t = DownloadTask::new(
        Uuid::new_v4(), Engine::Video, TaskKind::Models, "evil", "v1",
        vec![FileItem {
            name: "evil".into(), path: "../h3-p12-outside-should-not-delete.bin".into(),
            url: "http://127.0.0.1/e".into(), size: 4, sha: None, version: None,
        }],
        vec![], false, false,
    );
    let id = t.id;
    mgr.tasks.write().unwrap().insert(id, t);

    let err = mgr.delete_task(id).expect_err("路径穿越必须报错");
    assert!(err.contains("路径解析失败"), "{}", err);
    assert!(outside.exists(), "路径穿越文件绝不能被删除");
    std::fs::remove_file(&outside).ok();
}
