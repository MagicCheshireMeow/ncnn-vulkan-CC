

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::model::QueueTask;


pub const QUEUE_FILE_VERSION: u32 = crate::constants::QUEUE_FILE_VERSION;

pub const MAX_TERMINAL_TASKS: usize = 50;


pub fn file_path(root: &Path) -> PathBuf {
    root.join(crate::constants::QUEUE_FILE_NAME)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredDocument {
    version: u32,
    tasks: Vec<QueueTask>,
}


pub fn save_tasks(root: &Path, tasks: &[QueueTask]) -> Result<(), String> {
    let path = file_path(root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建队列文件目录失败: {}", e))?;
    }

    let mut active: Vec<QueueTask> = Vec::new();
    let mut terminal: Vec<QueueTask> = Vec::new();
    for task in tasks {
        if task.status.is_terminal() {
            terminal.push(task.clone());
        } else {
            active.push(task.clone());
        }
    }
    terminal.sort_by(|a, b| {
        a.created_at
            .partial_cmp(&b.created_at)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if terminal.len() > MAX_TERMINAL_TASKS {
        let drop_count = terminal.len() - MAX_TERMINAL_TASKS;
        terminal.drain(..drop_count);
    }
    active.extend(terminal);
    let doc = StoredDocument { version: QUEUE_FILE_VERSION, tasks: active };
    let text = serde_json::to_string_pretty(&doc)
        .map_err(|e| format!("队列序列化失败: {}", e))?;
    let mut temp = path.as_os_str().to_os_string();
    temp.push(crate::constants::CONFIG_TMP_SUFFIX);
    let temp_path = PathBuf::from(temp);
    fs::write(&temp_path, text.as_bytes()).map_err(|e| format!("写队列临时文件失败: {}", e))?;
    if let Err(err) = crate::config::store::atomic_replace(&temp_path, &path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("原子替换队列文件失败: {}", err));
    }
    crate::diagnostics::log(format!(
        "queue:persist file={} tasks={}",
        path.display(),
        doc.tasks.len()
    ));
    Ok(())
}


pub fn load_tasks(root: &Path) -> Result<Vec<QueueTask>, String> {
    let path = file_path(root);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("读取队列文件失败: {}", e))?;
    let doc: StoredDocument =
        serde_json::from_str(&text).map_err(|e| format!("队列 JSON 损坏: {}", e))?;
    if doc.version != QUEUE_FILE_VERSION {
        return Err(format!(
            "队列版本不兼容: {} != {}",
            doc.version, QUEUE_FILE_VERSION
        ));
    }
    let mut tasks = Vec::with_capacity(doc.tasks.len());
    let mut skipped = 0usize;
    let mut seen_ids = std::collections::HashSet::new();
    for task in doc.tasks {


        if task.id.trim().is_empty() {
            skipped += 1;
            crate::diagnostics::log("queue:restore skip empty id");
            continue;
        }
        if !task.snapshot.is_object() {
            skipped += 1;
            crate::diagnostics::log(format!("queue:restore skip bad snapshot id={}", task.id));
            continue;
        }
        if !seen_ids.insert(task.id.clone()) {
            skipped += 1;
            crate::diagnostics::log(format!("queue:restore skip duplicate id={}", task.id));
            continue;
        }
        tasks.push(task);
    }
    if skipped > 0 {
        crate::diagnostics::log(format!("queue:restore skipped={}", skipped));
    }
    Ok(tasks)
}
