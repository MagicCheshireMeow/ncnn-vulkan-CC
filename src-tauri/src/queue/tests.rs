

use std::fs;
use std::path::PathBuf;

use serde_json::{json, Value};
use uuid::Uuid;

use super::manager::QueueManager;
use super::model::{QueueStatus, QueueTask};
use super::persistence;
use super::scheduler;


fn temp_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "h3-queue-test-{}-{}-{}",
        std::process::id(),
        tag,
        Uuid::new_v4().simple()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("可创建队列测试目录");
    root
}

fn manager(root: &PathBuf) -> QueueManager {
    QueueManager::new(persistence::file_path(root))
}

fn cfg(engine: &str, prompt: &str) -> Value {
    if engine == "video" {
        json!({"mode": "t2va", "prompts": [prompt], "size": "832,480"})
    } else {
        json!({"engine": engine, "prompt": prompt, "size": "1024,1024"})
    }
}

fn task(id: &str, status: QueueStatus, paused_at: Option<f64>, created_at: f64) -> QueueTask {
    let mut t = QueueTask::from_cfg(&cfg("video", id), id.to_string(), created_at);
    t.status = status;
    t.paused_at = paused_at;
    t
}

fn ids(list: &Value) -> Vec<String> {
    list["tasks"]
        .as_array()
        .expect("tasks 必须是数组")
        .iter()
        .map(|item| item["id"].as_str().unwrap_or("").to_string())
        .collect()
}

fn statuses(list: &Value) -> Vec<String> {
    list["tasks"]
        .as_array()
        .expect("tasks 必须是数组")
        .iter()
        .map(|item| item["status"].as_str().unwrap_or("").to_string())
        .collect()
}

#[test]
fn select_next_prefers_queued_in_order() {
    let tasks = vec![
        task("A", QueueStatus::Queued, None, 1.0),
        task("B", QueueStatus::Paused, Some(1.0), 2.0),
        task("C", QueueStatus::Queued, None, 3.0),
    ];
    assert_eq!(scheduler::select_next(&tasks), Some(0));
    assert_eq!(tasks[scheduler::select_next(&tasks).unwrap()].id, "A");
}

#[test]
fn select_next_falls_back_to_earliest_paused() {
    let tasks = vec![
        task("A", QueueStatus::Paused, Some(20.0), 1.0),
        task("B", QueueStatus::Stopped, None, 2.0),
        task("C", QueueStatus::Paused, Some(10.0), 3.0),
        task("D", QueueStatus::Paused, Some(15.0), 4.0),
    ];
    assert_eq!(scheduler::select_next(&tasks), Some(2));
}

#[test]
fn select_next_never_picks_stopped_or_terminal() {
    let tasks = vec![
        task("A", QueueStatus::Stopped, None, 1.0),
        task("B", QueueStatus::Succeeded, None, 2.0),
        task("C", QueueStatus::Failed, None, 3.0),
    ];
    assert_eq!(scheduler::select_next(&tasks), None);
}

#[test]
fn select_next_none_when_running() {
    let tasks = vec![
        task("A", QueueStatus::Queued, None, 1.0),
        task("B", QueueStatus::Running, None, 2.0),
        task("C", QueueStatus::Paused, Some(1.0), 3.0),
    ];
    assert_eq!(scheduler::select_next(&tasks), None);
}

#[test]
fn pause_resume_stop_transitions() {
    let root = temp_root("transitions");
    let m = manager(&root);
    let a = m.enqueue(cfg("video", "A"))["id"].as_str().unwrap().to_string();
    let b = m.enqueue(cfg("image", "B"))["id"].as_str().unwrap().to_string();
    let c = m.enqueue(cfg("image", "C"))["id"].as_str().unwrap().to_string();

    assert_eq!(m.pause(&a)["ok"], json!(true));
    let list = m.list();
    assert_eq!(ids(&list), vec![b.clone(), c.clone(), a.clone()]);
    assert_eq!(statuses(&list), vec!["queued", "queued", "paused"]);

    assert_eq!(m.stop_task(&b)["ok"], json!(true));
    let list = m.list();
    assert_eq!(ids(&list), vec![c.clone(), a.clone(), b.clone()]);
    assert_eq!(statuses(&list), vec!["queued", "paused", "stopped"]);

    assert_eq!(m.next()["task"]["id"], json!(c));


    assert_eq!(m.finish(&c, 0, "success")["ok"], json!(true));
    assert_eq!(m.next()["task"]["id"], json!(a));
    assert_eq!(m.finish(&a, 0, "success")["ok"], json!(true));
    assert_eq!(m.next()["task"], json!(null));
    assert_eq!(m.resume(&b)["ok"], json!(true));
    assert_eq!(m.next()["task"]["id"], json!(b));
    let list = m.list();
    assert_eq!(ids(&list), vec![b, c, a]);
    assert_eq!(statuses(&list), vec!["running", "succeeded", "succeeded"]);
}

#[test]
fn move_and_reorder_only_queued() {
    let root = temp_root("ordering");
    let m = manager(&root);
    let a = m.enqueue(cfg("video", "A"))["id"].as_str().unwrap().to_string();
    let b = m.enqueue(cfg("image", "B"))["id"].as_str().unwrap().to_string();
    let c = m.enqueue(cfg("image", "C"))["id"].as_str().unwrap().to_string();

    assert_eq!(m.move_task(&a, 1)["ok"], json!(true));
    assert_eq!(ids(&m.list()), vec![b.clone(), a.clone(), c.clone()]);
    assert_eq!(m.reorder(&c, 0)["ok"], json!(true));
    assert_eq!(ids(&m.list()), vec![c.clone(), b.clone(), a.clone()]);

    assert_eq!(m.pause(&b)["ok"], json!(true));
    let before = ids(&m.list());
    assert_eq!(m.move_task(&b, -1)["ok"], json!(false));
    assert_eq!(m.reorder(&b, 0)["ok"], json!(false));
    assert_eq!(ids(&m.list()), before);
}

#[test]
fn finish_sets_terminal_and_reason() {
    let root = temp_root("finish");
    let m = manager(&root);
    let a = m.enqueue(cfg("video", "A"))["id"].as_str().unwrap().to_string();
    let b = m.enqueue(cfg("image", "B"))["id"].as_str().unwrap().to_string();

    assert_eq!(m.next()["task"]["id"], json!(a));
    assert_eq!(m.finish(&a, 0, "success")["ok"], json!(true));
    // 终态移到队列末尾（与持久化顺序一致），等待任务保持在活跃段前部。
    assert_eq!(ids(&m.list()), vec![b.clone(), a.clone()]);
    assert_eq!(statuses(&m.list()), vec!["queued", "succeeded"]);
    assert_eq!(m.list()["tasks"][1]["finishReason"], json!("success"));

    assert_eq!(m.next()["task"]["id"], json!(b));
    assert_eq!(m.finish(&b, 1, "stopped")["ok"], json!(true));
    assert_eq!(ids(&m.list()), vec![a.clone(), b.clone()]);
    assert_eq!(statuses(&m.list()), vec!["succeeded", "failed"]);
    assert_eq!(m.list()["tasks"][1]["finishReason"], json!("stopped"));
    assert_eq!(m.list()["tasks"][1]["error"], json!("stopped"));
}

#[test]
fn fifo_survives_finish_and_enqueue_while_running() {
    let root = temp_root("fifo_finish_enqueue");
    let m = manager(&root);
    let a = m.enqueue(cfg("video", "A"))["id"].as_str().unwrap().to_string();
    let b = m.enqueue(cfg("image", "B"))["id"].as_str().unwrap().to_string();
    assert_eq!(m.next()["task"]["id"], json!(a));
    let c = m.enqueue(cfg("image", "C"))["id"].as_str().unwrap().to_string();
    assert_eq!(m.finish(&a, 0, "success")["ok"], json!(true));
    assert_eq!(ids(&m.list()), vec![b.clone(), c.clone(), a.clone()],
        "完成项必须在队尾，活跃段保持连续");

    assert_eq!(m.next()["task"]["id"], json!(b));
    let d = m.enqueue(cfg("image", "D"))["id"].as_str().unwrap().to_string();
    assert_eq!(m.finish(&b, 0, "success")["ok"], json!(true));
    assert_eq!(ids(&m.list()), vec![c.clone(), d.clone(), a.clone(), b.clone()],
        "运行期间新入队任务必须排在既有等待任务之后");

    assert_eq!(m.next()["task"]["id"], json!(c), "队首仍应是先入队的 C 而不是 D");
    assert_eq!(m.finish(&c, 0, "success")["ok"], json!(true));
    assert_eq!(m.next()["task"]["id"], json!(d));
}

#[test]
fn persist_failure_rolls_back_in_memory_state() {
    let root = temp_root("persist_fail_rollback");
    let mut m = manager(&root);
    let a = m.enqueue(cfg("video", "A"))["id"].as_str().unwrap().to_string();
    assert_eq!(m.list()["tasks"][0]["status"], json!("queued"));
    let blocker = root.join("blocked-as-file");
    fs::write(&blocker, b"x").unwrap();
    m.path = blocker.join("generation-queue.json");
    let paused = m.pause(&a);
    assert_eq!(paused["ok"], json!(false));
    assert_eq!(m.list()["tasks"][0]["status"], json!("queued"),
        "落盘失败后内存状态必须回滚，不能显示暂停成功");
    let enqueued = m.enqueue(cfg("image", "B"));
    assert_eq!(enqueued["ok"], json!(false));
    assert_eq!(m.list()["tasks"].as_array().unwrap().len(), 1);
}

#[test]
fn terminal_history_is_capped_in_memory_too() {
    let root = temp_root("terminal_cap_memory");
    let m = manager(&root);
    let mut last_ids = Vec::new();
    for i in 0..55 {
        let id = m.enqueue(cfg("image", &format!("T{}", i)))["id"].as_str().unwrap().to_string();
        assert_eq!(m.next()["task"]["id"], json!(id));
        assert_eq!(m.finish(&id, 0, "success")["ok"], json!(true));
        last_ids.push(id);
    }
    let list = m.list();
    let tasks = list["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), persistence::MAX_TERMINAL_TASKS,
        "内存历史应与持久化一致，最多保留 50 条终态");
    assert_eq!(tasks[0]["id"], json!(last_ids[5]), "应淘汰最早创建的终态项");
    assert_eq!(tasks[49]["id"], json!(last_ids[54]));
}

#[test]
fn restore_all_terminal_cleans_disk_queue_file() {
    let root = temp_root("restore_all_terminal");
    let first = manager(&root);
    let a = first.enqueue(cfg("image", "A"))["id"].as_str().unwrap().to_string();
    assert_eq!(first.next()["task"]["id"], json!(a));
    assert_eq!(first.finish(&a, 0, "success")["ok"], json!(true));
    let disk_path = persistence::file_path(&root);
    let before: Value = serde_json::from_str(&fs::read_to_string(&disk_path).unwrap()).unwrap();
    assert_eq!(before["tasks"].as_array().unwrap().len(), 1);

    let second = manager(&root);
    second.restore();
    assert_eq!(second.list()["tasks"].as_array().unwrap().len(), 0);
    let after: Value = serde_json::from_str(&fs::read_to_string(&disk_path).unwrap()).unwrap();
    assert_eq!(after["tasks"].as_array().unwrap().len(), 0,
        "恢复时丢弃全部终态后应同步清理磁盘文件");
}

#[test]
fn restore_running_to_queued_in_place() {
    let root = temp_root("restore_running");
    let original = vec![
        task("A", QueueStatus::Queued, None, 1.0),
        task("B", QueueStatus::Running, None, 2.0),
        task("C", QueueStatus::Paused, Some(5.0), 3.0),
        task("D", QueueStatus::Stopped, None, 4.0),
    ];
    persistence::save_tasks(&root, &original).expect("可保存队列");
    let m = manager(&root);
    m.restore();

    let list = m.list();
    assert_eq!(ids(&list), vec!["A", "B", "C", "D"]);
    assert_eq!(statuses(&list), vec!["queued", "queued", "paused", "stopped"]);
    assert_eq!(list["resumeNotice"], json!(1));
    assert_eq!(m.list()["resumeNotice"], json!(0));
}

#[test]
fn restore_drops_terminal_keeps_others() {
    let root = temp_root("restore_terminal");
    let original = vec![
        task("A", QueueStatus::Queued, None, 1.0),
        task("B", QueueStatus::Succeeded, None, 2.0),
        task("C", QueueStatus::Paused, Some(8.0), 3.0),
        task("D", QueueStatus::Failed, None, 4.0),
        task("E", QueueStatus::Stopped, None, 5.0),
    ];
    persistence::save_tasks(&root, &original).expect("可保存队列");
    let m = manager(&root);
    m.restore();
    let list = m.list();
    assert_eq!(ids(&list), vec!["A", "C", "E"]);
    assert_eq!(statuses(&list), vec!["queued", "paused", "stopped"]);
    assert_eq!(list["tasks"][1]["pausedAt"], json!(8.0));
}

#[test]
fn persist_save_load_roundtrip() {
    let root = temp_root("roundtrip");
    let mut first = task("A", QueueStatus::Paused, Some(12.5), 1.25);
    first.snapshot = json!({
        "engine": "image", "prompt": "赛博城市", "images": ["a.png", "b.png"],
        "steps": 6, "seed": 42, "sizeExplicit": false
    });
    first.display_name = "MiniMax H3 Image · 赛博城市".to_string();
    first.finish_reason = None;
    first.error = String::new();
    let second = task("B", QueueStatus::Queued, None, 2.5);
    persistence::save_tasks(&root, &[first.clone(), second.clone()]).expect("可保存队列");

    let loaded = persistence::load_tasks(&root).expect("可读取队列");
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].id, first.id);
    assert_eq!(loaded[0].status, QueueStatus::Paused);
    assert_eq!(loaded[0].paused_at, Some(12.5));
    assert_eq!(loaded[0].snapshot, first.snapshot);
    assert_eq!(loaded[0].display_name, first.display_name);
    assert_eq!(loaded[1].id, second.id);
    assert_eq!(loaded[1].status, QueueStatus::Queued);
}

#[test]
fn persist_corrupt_file_falls_back_empty() {
    let root = temp_root("corrupt");
    fs::write(persistence::file_path(&root), b"{not valid json").expect("可写坏档");
    let m = manager(&root);
    m.restore();
    let list = m.list();
    assert_eq!(list["tasks"].as_array().map(|a| a.len()), Some(0));
    assert_eq!(list["ok"], json!(true));


    fs::write(
        persistence::file_path(&root),
        json!({"version": 999, "tasks": []}).to_string(),
    )
    .expect("可写错版本");
    let other = manager(&root);
    other.restore();
    assert_eq!(other.list()["tasks"].as_array().map(|a| a.len()), Some(0));
}

#[test]
fn persist_atomic_no_tmp_leftover() {
    let root = temp_root("atomic");
    let path = persistence::file_path(&root);
    persistence::save_tasks(&root, &[task("A", QueueStatus::Queued, None, 1.0)])
        .expect("可保存队列");
    assert!(path.is_file());
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(crate::constants::CONFIG_TMP_SUFFIX);
    assert!(!PathBuf::from(tmp).exists());
    let text = fs::read_to_string(&path).expect("可读队列");
    assert!(text.contains("\"version\": 1"));
    assert!(text.contains("\"displayName\""));
}

#[test]
fn snapshot_immutability() {
    let root = temp_root("snapshot");
    let m = manager(&root);
    let mut original = cfg("video", "提交瞬间的提示词");
    let expected_snapshot = original.clone();
    let enqueued = m.enqueue(original.clone());
    let id = enqueued["id"].as_str().unwrap().to_string();


    original["prompts"][0] = json!("改动后的提示词");
    original["size"] = json!("1920,1088");
    assert_ne!(original, expected_snapshot);
    let list = m.list();
    let snapshot = &list["tasks"][0]["snapshot"];
    assert_eq!(snapshot, &expected_snapshot);
    assert!(snapshot.get("engine").is_none());
    assert_eq!(list["tasks"][0]["id"], json!(id));
    assert_eq!(list["tasks"][0]["engine"], json!("video"));
}

#[test]
fn restore_keeps_queue_state_after_reopen() {
    let root = temp_root("reopen");
    let m1 = manager(&root);
    let a = m1.enqueue(cfg("video", "A"))["id"].as_str().unwrap().to_string();
    let b = m1.enqueue(cfg("image", "B"))["id"].as_str().unwrap().to_string();
    assert_eq!(m1.pause(&a)["ok"], json!(true));
    m1.persist_now();

    let m2 = manager(&root);
    m2.restore();
    let list = m2.list();
    assert_eq!(ids(&list), vec![b, a]);
    assert_eq!(statuses(&list), vec!["queued", "paused"]);
}
