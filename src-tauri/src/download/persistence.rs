

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::state::{CancelToken, DownloadTask, FileItem, TaskKind, TaskStatus, VerifyState};
use crate::engine::Engine;


pub const TASKS_FILE_NAME: &str = "download-tasks.json";

pub const TASKS_FILE_VERSION: u32 = 1;

pub const MAX_TERMINAL_TASKS: usize = 50;


pub fn file_path(root: &Path) -> PathBuf {
    root.join(TASKS_FILE_NAME)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredFile {
    name: String,
    path: String,
    url: String,
    size: u64,
    sha: Option<String>,
    version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredTask {
    id: String,
    engine: String,
    kind: String,
    label: String,
    version: String,
    files: Vec<StoredFile>,
    total: u64,
    downloaded: u64,
    status: String,
    verify: String,
    workflows: Vec<String>,
    video_ref: bool,
    full: bool,
    attempt: u8,
    error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredDocument {
    version: u32,
    tasks: Vec<StoredTask>,
}

impl StoredTask {
    fn from_task(task: &DownloadTask) -> Self {
        Self {
            id: task.id.to_string(),
            engine: task.engine.key().to_string(),
            kind: task.kind.as_str().to_string(),
            label: task.label.clone(),
            version: task.version.clone(),
            files: task.files.iter().map(|f| StoredFile {
                name: f.name.clone(),
                path: f.path.clone(),
                url: f.url.clone(),
                size: f.size,
                sha: f.sha.clone(),
                version: f.version.clone(),
            }).collect(),
            total: task.total,
            downloaded: task.downloaded,
            status: task.status.as_str().to_string(),
            verify: task.verify.as_str().to_string(),
            workflows: task.workflows.clone(),
            video_ref: task.video_ref,
            full: task.full,
            attempt: task.attempt,
            error: task.error.clone(),
        }
    }

    fn into_task(self) -> Result<DownloadTask, String> {
        let id = Uuid::parse_str(&self.id).map_err(|e| format!("非法任务 id {}: {}", self.id, e))?;
        let files: Vec<FileItem> = self.files.into_iter().map(|f| FileItem {
            name: f.name,
            path: f.path,
            url: f.url,
            size: f.size,
            sha: f.sha,
            version: f.version,
        }).collect();
        let mut task = DownloadTask::new(
            id,
            Engine::from_key(&self.engine),
            TaskKind::from_str(&self.kind),
            self.label,
            self.version,
            files,
            self.workflows,
            self.video_ref,
            self.full,
        );

        if task.total == 0 && self.total > 0 {
            task.total = self.total;
        }
        task.downloaded = self.downloaded;
        task.speed = 0;
        task.status = TaskStatus::from_str(&self.status);
        task.verify = VerifyState::from_str(&self.verify);
        task.attempt = self.attempt;
        task.error = self.error;
        task.cancel = CancelToken::new();
        Ok(task)
    }
}


pub fn save_tasks(root: &Path, tasks: &[DownloadTask]) -> Result<(), String> {
    let path = file_path(root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建任务清单目录失败: {}", e))?;
    }

    let mut active: Vec<StoredTask> = Vec::new();
    let mut terminal: Vec<StoredTask> = Vec::new();
    for task in tasks {
        if task.status.is_terminal() {
            terminal.push(StoredTask::from_task(task));
        } else {
            active.push(StoredTask::from_task(task));
        }
    }
    terminal.sort_by(|a, b| a.id.cmp(&b.id));
    if terminal.len() > MAX_TERMINAL_TASKS {
        let drop = terminal.len() - MAX_TERMINAL_TASKS;
        terminal.drain(..drop);
    }
    let mut all = active;
    all.extend(terminal);
    all.sort_by(|a, b| a.id.cmp(&b.id));

    let doc = StoredDocument { version: TASKS_FILE_VERSION, tasks: all };
    let text = serde_json::to_string_pretty(&doc).map_err(|e| format!("任务清单序列化失败: {}", e))?;
    let mut temp = path.as_os_str().to_os_string();
    temp.push(".tmp");
    let temp_path = PathBuf::from(temp);
    fs::write(&temp_path, text.as_bytes()).map_err(|e| format!("写任务清单临时文件失败: {}", e))?;
    if let Err(err) = crate::config::store::atomic_replace(&temp_path, &path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("原子替换任务清单失败: {}", err));
    }
    crate::diagnostics::log(format!(
        "download:persist file={} tasks={}",
        path.display(),
        doc.tasks.len()
    ));
    Ok(())
}


pub fn load_tasks(root: &Path) -> Result<(Vec<DownloadTask>, usize), String> {
    let path = file_path(root);
    if !path.exists() {
        return Ok((Vec::new(), 0));
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("读取任务清单失败: {}", e))?;
    let doc: StoredDocument = serde_json::from_str(&text)
        .map_err(|e| format!("任务清单 JSON 损坏: {}", e))?;
    if doc.version != TASKS_FILE_VERSION {
        return Err(format!("任务清单版本不兼容: {} != {}", doc.version, TASKS_FILE_VERSION));
    }
    let mut tasks = Vec::with_capacity(doc.tasks.len());
    let mut skipped = 0usize;
    for stored in doc.tasks {
        match stored.into_task() {
            Ok(task) => tasks.push(task),
            Err(error) => {
                skipped += 1;
                crate::diagnostics::log(format!("download:restore skip error={}", error));
            }
        }
    }
    Ok((tasks, skipped))
}
