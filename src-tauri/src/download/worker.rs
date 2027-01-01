

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::sync::Notify;
use uuid::Uuid;

use super::extract::{cleanup_zip, commit_program_config, extract_program_zip, RESTART_TOAST};
use super::models_task::{commit_model_config, plan_model_downloads};
use super::persistence;
use super::resume::{
    classify_stream_error, content_range_from_headers, decide_resume, describe_http_failure,
    discard, fallback_error, log_safe_url, part_path, prepare_request, stream_error_chain,
    stream_error_message, StreamErrorKind,
};
use super::state::{
    safe_join, CancelToken, DownloadTask, FileItem, TaskKind, TaskStatus, VerifyState, WriteGuard,
};
use super::verify::{cleanup_failed, finalize_download};
use crate::config::store::ConfigStore;
use crate::events::EventBus;
use crate::lifecycle::CloseGuardState;
use crate::net::client::NetConfig;
use crate::net::mirror::apply_github_mirror;


fn header_value(headers: &[(String, String)], name: &str) -> String {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.clone())
        .unwrap_or_default()
}


const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

const STREAM_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

const MAX_STREAM_RETRIES: u8 = 6;

const PROGRESS_STEP_BYTES: u64 = 512 * 1024;


enum StreamAttempt {

    Complete,

    Retry { kind: StreamErrorKind, detail: String },

    Cancelled,

    Fatal(String),
}


#[derive(Debug, Clone, Copy)]
struct SpeedSample {
    bytes: u64,
    at: std::time::Instant,
    speed: i64,
}


#[derive(Debug, Default)]
pub struct SpeedTracker {
    samples: Mutex<HashMap<Uuid, SpeedSample>>,
}

impl SpeedTracker {

    pub fn sample(&self, id: Uuid, bytes: u64) -> i64 {
        let now = std::time::Instant::now();
        let mut samples = self.samples.lock().expect("SpeedTracker 污染");
        match samples.get_mut(&id) {
            Some(previous) => {


                if bytes < previous.bytes {
                    previous.bytes = bytes;
                    previous.at = now;
                    previous.speed = 0;
                    return 0;
                }
                let elapsed = now.duration_since(previous.at);
                let delta = bytes.saturating_sub(previous.bytes);
                if elapsed >= SPEED_WINDOW || delta >= SPEED_BYTE_WINDOW {
                    let delta = bytes.saturating_sub(previous.bytes);
                    let speed = if elapsed.as_secs_f64() > 0.0 {
                        ((delta as f64 / elapsed.as_secs_f64()) as i64).max(0)
                    } else {
                        0
                    };
                    previous.bytes = bytes;
                    previous.at = now;
                    previous.speed = speed;
                    speed
                } else {

                    previous.speed
                }
            }
            None => {
                samples.insert(id, SpeedSample { bytes, at: now, speed: 0 });
                0
            }
        }
    }


    pub fn reset(&self, id: Uuid) {
        let mut samples = self.samples.lock().expect("SpeedTracker 污染");
        samples.remove(&id);
    }
}


const SPEED_WINDOW: std::time::Duration = std::time::Duration::from_millis(100);

const SPEED_BYTE_WINDOW: u64 = 4 * 1024 * 1024;


#[derive(Debug, Clone)]
struct ProgressCounter {

    base: u64,

    initial: u64,

    written: u64,
}


pub fn clamp_concurrency(value: i64) -> usize {
    value.clamp(1, 4) as usize
}


pub fn max_concurrent(store: &ConfigStore) -> usize {
    let value = store.get("download.maxConcurrent", json!(2));
    let n = value.as_i64().or_else(|| value.as_u64().map(|v| v as i64)).unwrap_or(2);
    clamp_concurrency(n)
}


#[derive(Debug, Default)]
pub struct TaskQueue {
    inner: Mutex<VecDeque<Uuid>>,
    notify: Notify,
}

impl TaskQueue {
    pub fn push_front(&self, id: Uuid) {
        self.inner.lock().expect("queue 污染").push_front(id);
        self.notify.notify_one();
    }

    pub fn push_back(&self, id: Uuid) {
        self.inner.lock().expect("queue 污染").push_back(id);
        self.notify.notify_one();
    }

    pub fn remove(&self, id: Uuid) -> bool {
        let mut q = self.inner.lock().expect("queue 污染");
        if let Some(pos) = q.iter().position(|x| *x == id) {
            q.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn len(&self) -> usize {
        self.inner.lock().expect("queue 污染").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn pop(&self) -> Option<Uuid> {
        self.inner.lock().expect("queue 污染").pop_front()
    }

    pub async fn notified(&self) {
        self.notify.notified().await;
    }
}


pub struct DownloadManager {
    pub tasks: RwLock<std::collections::HashMap<Uuid, DownloadTask>>,
    pub queue: TaskQueue,
    pub running: AtomicUsize,
    pub store: Arc<ConfigStore>,
    pub bus: Option<Arc<EventBus>>,
    pub root: PathBuf,
    pub writers: WriteGuard,
    pub net_config: NetConfig,
    pub max_attempts: u8,

    pub busy_guard: Option<Arc<CloseGuardState>>,

    pub speed: SpeedTracker,

    progress: Mutex<HashMap<Uuid, ProgressCounter>>,

    pub client: reqwest::Client,

    pub tasks_file: PathBuf,

    persist_lock: Mutex<()>,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeleteResult {

    pub parts_removed: usize,

    pub bytes_freed: u64,
}

impl DownloadManager {
    pub fn new(store: Arc<ConfigStore>, bus: Option<Arc<EventBus>>, root: PathBuf) -> Self {
        let cfg = store.load();
        let um = cfg.get("updateManager").cloned().unwrap_or(json!({}));
        let tasks_file = persistence::file_path(&root);
        Self {
            tasks: RwLock::new(std::collections::HashMap::new()),
            queue: TaskQueue::default(),
            running: AtomicUsize::new(0),
            net_config: NetConfig::from_update_manager(&um),
            store,
            bus,
            root,
            writers: WriteGuard::default(),
            max_attempts: 3,
            busy_guard: None,
            speed: SpeedTracker::default(),
            progress: Mutex::new(HashMap::new()),


            client: reqwest::Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .tcp_nodelay(true)
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
            tasks_file,
            persist_lock: Mutex::new(()),
        }
    }


    pub fn with_busy_guard(mut self, guard: Arc<CloseGuardState>) -> Self {
        self.busy_guard = Some(guard);
        self
    }


    fn sync_busy_state(&self) {
        if let Some(guard) = &self.busy_guard {
            let active = self.active_count() > 0;
            guard.set_download_busy(active);
        }
    }


    #[cfg(test)]
    pub fn sync_busy_state_for_test(&self) {
        self.sync_busy_state();
    }


    pub fn persist_now(&self) {

        let _guard = self.persist_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let tasks: Vec<DownloadTask> = self.tasks.read()
            .expect("tasks 污染")
            .values()
            .cloned()
            .collect();
        if let Err(error) = persistence::save_tasks(&self.root, &tasks) {
            crate::diagnostics::log(format!(
                "download:persist file={} error={}",
                self.tasks_file.display(), error
            ));
        }
    }


    pub fn restore_tasks(self: &Arc<Self>) -> usize {
        let restored = self.restore_tasks_no_pump();
        self.sync_busy_state();
        self.pump();
        restored
    }


    pub fn restore_tasks_no_pump(self: &Arc<Self>) -> usize {
        let um = self.store.load()
            .get("updateManager").cloned().unwrap_or(json!({}));
        let (stored, skipped, error) = match persistence::load_tasks(&self.root) {
            Ok((tasks, skipped)) => (tasks, skipped, String::new()),
            Err(err) => (Vec::new(), 0usize, err),
        };
        let mut restored = 0usize;
        let had_tasks = !stored.is_empty();
        for mut task in stored {
            if task.status.counts_as_active() {
                task.downloaded = self.disk_downloaded(&task, &um);
                task.speed = 0;
                task.status = TaskStatus::Queued;
                task.attempt = 0;
                task.error.clear();
                task.verify = VerifyState::None;
                task.cancel = CancelToken::new();
                let id = task.id;
                let kind = task.kind;
                self.speed.reset(id);
                self.invalidate_progress(id);
                match kind {
                    TaskKind::Program => self.queue.push_front(id),
                    TaskKind::Models => self.queue.push_back(id),
                }
                self.tasks.write().expect("tasks 污染").insert(id, task);
                restored += 1;
            } else {
                self.tasks.write().expect("tasks 污染").insert(task.id, task);
            }
        }
        if !error.is_empty() {

            let _ = persistence::save_tasks(&self.root, &[]);
        } else if had_tasks {


            self.persist_now();
        }
        crate::diagnostics::log(format!(
            "download:restore file={} restored={} skipped={} error={}",
            self.tasks_file.display(), restored, skipped, error
        ));
        restored
    }


    pub fn enqueue(self: &Arc<Self>, task: DownloadTask) -> Uuid {
        let id = task.id;

        self.speed.reset(id);
        self.invalidate_progress(id);
        match task.kind {
            TaskKind::Program => self.queue.push_front(id),
            TaskKind::Models => self.queue.push_back(id),
        }
        self.tasks.write().expect("tasks 污染").insert(id, task);
        self.emit_task_state(id);
        crate::diagnostics::log(format!(
            "download:enqueue id={} kind={} active={}",
            id,
            match self.tasks.read().expect("tasks 污染").get(&id).map(|t| t.kind.as_str()) {
                Some(kind) => kind.to_string(),
                None => "unknown".to_string(),
            },
            self.active_count()
        ));

        self.sync_busy_state();
        self.persist_now();
        self.pump();
        id
    }


    pub fn active_count(&self) -> usize {
        self.tasks
            .read()
            .expect("tasks 污染")
            .values()
            .filter(|t| t.status.counts_as_active())
            .count()
    }


    pub fn cancel(&self, id: Uuid) -> bool {


        let changed = {
            let mut tasks = self.tasks.write().expect("tasks 污染");
            match tasks.get_mut(&id) {
                Some(task) => {
                    if task.status == TaskStatus::Queued {
                        self.queue.remove(id);
                    }
                    task.cancel()
                }
                None => false,
            }
        };
        if changed {
            self.emit_task_state(id);
            self.sync_busy_state();
            self.persist_now();
        }
        changed
    }


    pub fn delete_task(self: &Arc<Self>, id: Uuid) -> Result<DeleteResult, String> {

        let task = {
            let tasks = self.tasks.read().expect("tasks 污染");
            match tasks.get(&id) {
                Some(t) => t.clone(),
                None => return Err("任务不存在或已被删除".to_string()),
            }
        };


        if task.status.counts_as_active() {
            self.cancel(id);
        }


        let cfg = self.store.load();
        let um = cfg.get("updateManager").cloned().unwrap_or(json!({}));
        let mut parts_removed = 0usize;
        let mut bytes_freed = 0u64;
        let mut errors: Vec<String> = Vec::new();
        let mut pending_cleanup: Vec<std::path::PathBuf> = Vec::new();
        for file in &task.files {
            let final_path = match self.final_path_for(&task, file, &um) {
                Ok(path) => path,
                Err(err) => {
                    errors.push(format!("路径解析失败 {}：{}", file.path, err));
                    continue;
                }
            };
            let part = part_path(&final_path);
            match Self::remove_part_after_cancel(&part) {
                Ok(Some(size)) => {
                    parts_removed += 1;
                    bytes_freed = bytes_freed.saturating_add(size);
                }
                Ok(None) => {

                }
                Err(err) => {
                    // 活动下载线程可能仍持有文件句柄：任务记录照常移除，临时文件交给后台重试清理。
                    crate::diagnostics::log(format!(
                        "download:delete_deferred task={} path={} error={}",
                        id, part.display(), err
                    ));
                    pending_cleanup.push(part);
                }
            }
        }


        self.queue.remove(id);
        self.tasks.write().expect("tasks 污染").remove(&id);
        self.speed.reset(id);
        self.invalidate_progress(id);


        self.sync_busy_state();
        self.persist_now();

        if !pending_cleanup.is_empty() {
            let mut paths = pending_cleanup;
            tauri::async_runtime::spawn(async move {
                for _ in 0..50 {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    paths.retain(|path| path.exists());
                    if paths.is_empty() {
                        return;
                    }
                    let mut still = Vec::new();
                    for path in &paths {
                        if let Err(err) = std::fs::remove_file(path) {
                            if path.exists() {
                                crate::diagnostics::log(format!(
                                    "download:delete_retry_failed path={} error={}",
                                    path.display(), err
                                ));
                                still.push(path.clone());
                            }
                        }
                    }
                    if still.is_empty() {
                        return;
                    }
                    paths = still;
                }
            });
        }


        crate::diagnostics::log(format!(
            "download:delete task={} parts_removed={} bytes_freed={}",
            id, parts_removed, bytes_freed
        ));

        if errors.is_empty() {
            Ok(DeleteResult { parts_removed, bytes_freed })
        } else {
            Err(errors.join("；"))
        }
    }


    fn remove_part_after_cancel(part: &std::path::Path) -> Result<Option<u64>, String> {
        const RETRIES: usize = 20;
        const DELAY_MS: u64 = 25;
        let mut last_error: Option<String> = None;
        for attempt in 0..RETRIES {
            match std::fs::metadata(part) {
                Ok(meta) => {
                    let size = meta.len();
                    match std::fs::remove_file(part) {
                        Ok(()) => return Ok(Some(size)),
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                            return Ok(None);
                        }
                        Err(err) => {
                            last_error = Some(err.to_string());
                            std::thread::sleep(std::time::Duration::from_millis(DELAY_MS));
                            let _ = attempt;
                        }
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(err) => return Err(err.to_string()),
            }
        }
        Err(last_error.unwrap_or_else(|| "未知错误".to_string()))
    }


    pub fn retry(self: &Arc<Self>, id: Uuid) -> bool {
        let cfg = self.store.load();
        let um = cfg.get("updateManager").cloned().unwrap_or(json!({}));
        let part_bytes = {
            let tasks = self.tasks.read().expect("tasks 污染");
            match tasks.get(&id) {

                Some(t) => self.disk_downloaded(t, &um),
                None => return false,
            }
        };
        let (ok, kind) = {
            let mut tasks = self.tasks.write().expect("tasks 污染");
            match tasks.get_mut(&id) {
                Some(task) => {
                    let ok = task.retry(part_bytes);
                    (ok, task.kind)
                }
                None => return false,
            }
        };
        if ok {

            self.speed.reset(id);
        self.invalidate_progress(id);
            match kind {
                TaskKind::Program => self.queue.push_front(id),
                _ => self.queue.push_back(id),
            }
            self.emit_task_state(id);
            self.sync_busy_state();
            self.persist_now();
            self.pump();
        }
        ok
    }


    pub fn clear_finished(&self) -> usize {
        let removed = {
            let mut tasks = self.tasks.write().expect("tasks 污染");
            let before = tasks.len();
            tasks.retain(|_, t| !t.status.is_terminal());
            before - tasks.len()
        };
        self.sync_busy_state();
        self.persist_now();
        removed
    }


    pub fn snapshots(&self) -> Vec<serde_json::Value> {
        let cfg = self.store.load();
        let um = cfg.get("updateManager").cloned().unwrap_or(json!({}));
        let active_bytes: Vec<(Uuid, u64)> = {
            let tasks = self.tasks.read().expect("tasks 污染");
            tasks.values()
                .filter(|t| !t.status.is_terminal())
                .map(|t| (t.id, self.cached_downloaded(t, &um)))
                .collect()
        };
        {
            let mut tasks = self.tasks.write().expect("tasks 污染");
            for (id, bytes) in active_bytes {
                if let Some(t) = tasks.get_mut(&id) {
                    t.downloaded = bytes;
                }
            }
        }
        self.tasks
            .read()
            .expect("tasks 污染")
            .values()
            .map(|t| t.snapshot())
            .collect()
    }


    pub fn pump(self: &Arc<Self>) {
        loop {
            let limit = max_concurrent(&self.store);
            let running = self.running.load(Ordering::SeqCst);
            if running >= limit || self.queue.is_empty() {
                break;
            }
            self.running.fetch_add(1, Ordering::SeqCst);
            let manager = self.clone();


            crate::diagnostics::log(format!(
                "download:pump_spawn running={} limit={} queue={}",
                running + 1,
                limit,
                self.queue.len()
            ));
            let _handle: tauri::async_runtime::JoinHandle<()> = tauri::async_runtime::spawn(async move {
                manager.worker_loop().await;
                manager.running.fetch_sub(1, Ordering::SeqCst);
                manager.pump();
            });
        }
    }

    async fn worker_loop(&self) {
        while let Some(id) = self.queue.pop() {
            crate::diagnostics::log(format!("download:worker_start task={}", id));
            let task = {
                let tasks = self.tasks.read().expect("tasks 污染");
                match tasks.get(&id) {
                    Some(t) if t.status == TaskStatus::Queued && !t.cancel.is_cancelled() => t.clone(),
                    _ => continue,
                }
            };
            self.run_task(&task).await;

            self.sync_busy_state();
        }
    }


    async fn run_task(&self, task: &DownloadTask) {
        loop {
            {
                let mut tasks = self.tasks.write().expect("tasks 污染");
                if let Some(t) = tasks.get_mut(&task.id) {
                    if !t.begin() {
                        return;
                    }
                    t.attempt += 1;
                }
            }
            self.emit_task_state(task.id);

            let result = self.download_all_files(task).await;
            match result {
                Ok(()) => {
                    let mut tasks = self.tasks.write().expect("tasks 污染");
                    if let Some(t) = tasks.get_mut(&task.id) {
                        if t.cancel.is_cancelled() {
                            t.status = TaskStatus::Cancelled;
                        } else if t.begin_verify() {
                            t.succeed();
                        }
                    }
                    drop(tasks);
                    self.emit_task_state(task.id);
                    self.persist_now();
                    return;
                }
                Err(err) => {
                    let (cancelled, attempt, is_fatal) = {
                        let mut tasks = self.tasks.write().expect("tasks 污染");
                        match tasks.get_mut(&task.id) {
                            Some(t) => {
                                if t.cancel.is_cancelled() {
                                    t.status = TaskStatus::Cancelled;
                                    (true, t.attempt, true)
                                } else if t.attempt >= self.max_attempts {
                                    t.fail(&err);
                                    (false, t.attempt, true)
                                } else {
                                    t.status = TaskStatus::Queued;
                                    t.error = err.clone();
                                    (false, t.attempt, false)
                                }
                            }
                            None => return,
                        }
                    };
                    self.emit_task_state(task.id);
                    if cancelled || is_fatal {
                        self.persist_now();
                        return;
                    }

                    let backoff = 1u64 << (attempt.saturating_sub(1)).min(2);
                    tokio::time::sleep(std::time::Duration::from_secs(backoff)).await;
                    let still_queued = self.tasks.read().expect("tasks 污染")
                        .get(&task.id).is_some_and(|t| t.status == TaskStatus::Queued && !t.cancel.is_cancelled());
                    if !still_queued {
                        return;
                    }
                }
            }
        }
    }


    fn final_path_for(
        &self,
        task: &DownloadTask,
        file: &FileItem,
        um: &Value,
    ) -> Result<std::path::PathBuf, String> {
        match task.kind {
            TaskKind::Program => safe_join(&self.root, &file.path),
            TaskKind::Models => {
                let root = super::models_task::engine_model_root_under(&self.root, um, task.engine);
                safe_join(&root, &file.path)
            }
        }
    }


    fn disk_downloaded(&self, task: &DownloadTask, um: &Value) -> u64 {
        task.files.iter().map(|file| {
            let final_path = match self.final_path_for(task, file, um) {
                Ok(path) => path,
                Err(_) => return 0u64,
            };
            let cap = if file.size > 0 { file.size } else { u64::MAX };
            let final_len = std::fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
            if final_len > 0 {
                return final_len.min(cap);
            }
            std::fs::metadata(part_path(&final_path))
                .map(|m| m.len()).unwrap_or(0).min(cap)
        }).sum()
    }


    fn cached_downloaded(&self, task: &DownloadTask, um: &Value) -> u64 {
        if let Some(counter) = self.progress.lock().expect("progress 污染").get(&task.id) {
            return counter.base
                .saturating_add(counter.initial)
                .saturating_add(counter.written);
        }
        self.disk_downloaded(task, um)
    }


    fn invalidate_progress(&self, id: Uuid) {
        self.progress.lock().expect("progress 污染").remove(&id);
    }


    fn refresh_progress(&self, task: &DownloadTask, um: &Value) -> (u64, u128) {
        let stat_started = std::time::Instant::now();
        let downloaded = self.cached_downloaded(task, um);
        let stat_us = stat_started.elapsed().as_micros();
        {
            let mut tasks = self.tasks.write().expect("tasks 污染");
            if let Some(t) = tasks.get_mut(&task.id) {
                t.downloaded = downloaded;
            }
        }
        self.emit_progress(task.id, task);
        (downloaded, stat_us)
    }

    async fn download_all_files(&self, task: &DownloadTask) -> Result<(), String> {
        let config = self.store.load();
        let um = config.get("updateManager").cloned().unwrap_or(json!({}));
        let verify_enabled = um
            .get("download")
            .and_then(|d| d.get("verifySha256"))
            .and_then(|v| v.as_bool())
            .unwrap_or(true);

        for file in &task.files {
            let final_path = self.final_path_for(task, file, &um)?;

            if !self.writers.try_acquire(&final_path) {
                return Err(format!("文件正在被其他任务写入: {}", file.path));
            }
            self.refresh_progress(task, &um);
            let result = self.download_one(task, file, &final_path, verify_enabled, &um).await;
            self.writers.release(&final_path);
            self.refresh_progress(task, &um);
            result?;
            self.persist_now();
            if task.cancel.is_cancelled() {
                return Err("已取消".to_string());
            }
        }


        if task.cancel.is_cancelled() {
            return Err("已取消".to_string());
        }
        match task.kind {
            TaskKind::Program => self.commit_program(task)?,
            TaskKind::Models => self.commit_models(task)?,
        }
        Ok(())
    }


    async fn download_one(
        &self,
        task: &DownloadTask,
        file: &super::state::FileItem,
        final_path: &std::path::Path,
        verify_enabled: bool,
        um: &Value,
    ) -> Result<(), String> {
        let part = part_path(final_path);

        if let Some(parent) = final_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建下载目录失败: {}", e))?;
        }


        let client = &self.client;
        let mirror = um.get("githubMirror");

        for attempt in 0..=MAX_STREAM_RETRIES {
            if task.cancel.is_cancelled() {
                return Err("已取消".to_string());
            }
            let local_part = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);

            if file.size > 0 && local_part > file.size {
                crate::diagnostics::log(format!(
                    "download:part_oversize task={} file={} attempt={} part_bytes={} expected={} action=discard",
                    task.id, file.path, attempt, local_part, file.size
                ));
                discard(&part).map_err(|e| format!("清理异常临时文件失败：{}", e))?;
                self.invalidate_progress(task.id);
                if attempt == MAX_STREAM_RETRIES {
                    return Err(format!("本地临时文件大小异常，文件 {} 请重试", file.path));
                }
                continue;
            }

            if file.size > 0 && local_part == file.size {
                match finalize_download(
                    &part, final_path, file.size, file.sha.as_deref(), verify_enabled, None,
                ) {
                    Ok((verify, _cross_volume)) => {
                        self.invalidate_progress(task.id);
                        let mut tasks = self.tasks.write().expect("tasks 污染");
                        if let Some(t) = tasks.get_mut(&task.id) {
                            t.verify = verify;
                        }
                        return Ok(());
                    }
                    Err(err) => {
                        fail_cleanup(final_path, &part);
                        self.invalidate_progress(task.id);
                        if attempt == MAX_STREAM_RETRIES {
                            return Err(err);
                        }
                        continue;
                    }
                }
            }
            let (url, headers) = prepare_request(&file.url, mirror, local_part);
            let mut request = client.get(&url);
            for (k, v) in &headers {
                request = request.header(k, v);
            }
            let response = match request.send().await {
                Ok(response) => response,
                Err(err) => {
                    let kind = classify_stream_error(&err);
                    crate::diagnostics::log(format!(
                        "download:request_error task={} file={} url={} attempt={} category={} error={} chain={}",
                        task.id, file.path, log_safe_url(&url), attempt,
                        kind.as_str(), err, stream_error_chain(&err)
                    ));
                    self.invalidate_progress(task.id);
                    if attempt == MAX_STREAM_RETRIES {
                        return Err(stream_error_message(kind, &file.path));
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(200 * (attempt as u64 + 1))).await;
                    continue;
                }
            };
            let status = response.status().as_u16();
            let response_headers: Vec<(String, String)> = response.headers().iter()
                .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
                .collect();

            crate::diagnostics::log(format!(
                "download:response_head task={} file={} url={} attempt={} status={} content_encoding={} transfer_encoding={} content_length={} content_range={}",
                task.id, file.path, log_safe_url(&url), attempt, status,
                header_value(&response_headers, "content-encoding"),
                header_value(&response_headers, "transfer-encoding"),
                header_value(&response_headers, "content-length"),
                header_value(&response_headers, "content-range"),
            ));


            if status >= 400 {
                if status == 416 && local_part > 0 && attempt < MAX_STREAM_RETRIES {
                    crate::diagnostics::log(format!(
                        "download:range_not_satisfiable task={} file={} attempt={} part_bytes={} action=discard",
                        task.id, file.path, attempt, local_part
                    ));
                    discard(&part).map_err(|e| format!("清理过期临时文件失败：{}", e))?;
                    self.invalidate_progress(task.id);
                    continue;
                }
                if (500..=599).contains(&status) && attempt < MAX_STREAM_RETRIES {
                    crate::diagnostics::log(format!(
                        "download:http_retry task={} file={} attempt={}/{} status={}",
                        task.id, file.path, attempt + 1, MAX_STREAM_RETRIES + 1, status
                    ));
                    self.invalidate_progress(task.id);
                    tokio::time::sleep(std::time::Duration::from_millis(200 * (attempt as u64 + 1))).await;
                    continue;
                }
                let final_url = response.url().as_str().to_string();
                return Err(describe_http_failure(
                    status, &file.path, &url, &final_url, &response_headers,
                ));
            }
            let cr = content_range_from_headers(&response_headers);
            let decision = decide_resume(local_part, cr, file.size);
            if decision.discard_part {
                crate::diagnostics::log(format!(
                    "download:range_discard task={} file={} attempt={} bytes={} reason={}",
                    task.id, file.path, attempt, local_part, decision.reason
                ));
                discard(&part).map_err(|e| e.to_string())?;
                self.invalidate_progress(task.id);
                if attempt == MAX_STREAM_RETRIES {
                    return Err(fallback_error(&decision));
                }
                tokio::time::sleep(std::time::Duration::from_millis(200 * (attempt as u64 + 1))).await;
                continue;
            }


            let task_disk = self.disk_downloaded(task, um);
            self.progress.lock().expect("progress 污染").insert(
                task.id,
                ProgressCounter {
                    base: task_disk.saturating_sub(local_part),
                    initial: local_part,
                    written: 0,
                },
            );
            match self.stream_response(
                task, response, &url, &part, final_path, file, verify_enabled,
                decision.start, fallback_error(&decision), um,
            ).await {
                StreamAttempt::Complete => {
                    self.invalidate_progress(task.id);
                    return Ok(());
                }
                StreamAttempt::Cancelled => {
                    self.invalidate_progress(task.id);
                    return Err("已取消".to_string());
                }
                StreamAttempt::Fatal(msg) => {
                    self.invalidate_progress(task.id);
                    return Err(msg);
                }
                StreamAttempt::Retry { kind, detail } => {
                    let kept = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
                    crate::diagnostics::log(format!(
                        "download:stream_retry task={} file={} attempt={}/{} category={} kept_bytes={} detail={}",
                        task.id, file.path, attempt + 1, MAX_STREAM_RETRIES + 1,
                        kind.as_str(), kept, detail
                    ));
                    self.invalidate_progress(task.id);
                    if attempt == MAX_STREAM_RETRIES {
                        return Err(stream_error_message(kind, &file.path));
                    }
                    self.refresh_progress(task, um);
                    tokio::time::sleep(std::time::Duration::from_millis(200 * (attempt as u64 + 1))).await;
                }
            }
        }
        Err(stream_error_message(StreamErrorKind::Other, &file.path))
    }


    async fn stream_response(
        &self,
        task: &DownloadTask,
        response: reqwest::Response,
        request_url: &str,
        part: &std::path::Path,
        final_path: &std::path::Path,
        file: &super::state::FileItem,
        verify_enabled: bool,
        start: u64,
        fallback_error_msg: String,
        um: &Value,
    ) -> StreamAttempt {
        use std::io::Write;
        let status = response.status().as_u16();
        if status >= 400 {

            let response_headers: Vec<(String, String)> = response.headers().iter()
                .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
                .collect();
            let final_url = response.url().as_str().to_string();
            return StreamAttempt::Fatal(describe_http_failure(
                status, &file.path, request_url, &final_url, &response_headers,
            ));
        }
        let append = start > 0 && part.exists();
        let mut target = if append {
            let mut f = match std::fs::OpenOptions::new().append(true).open(part) {
                Ok(f) => f,
                Err(e) => return StreamAttempt::Fatal(e.to_string()),
            };
            if let Err(e) = f.flush() {
                return StreamAttempt::Fatal(e.to_string());
            }
            f
        } else {
            match std::fs::File::create(part) {
                Ok(f) => f,
                Err(e) => return StreamAttempt::Fatal(e.to_string()),
            }
        };
        let mut stream = response.bytes_stream();
        let mut written = 0u64;
        let mut last_progress = 0u64;
        let mut last_at = tokio::time::Instant::now();

        let stream_started = std::time::Instant::now();
        let mut perf_at = stream_started;
        let mut perf_written = 0u64;
        crate::diagnostics::log(format!(
            "download:perf task={} file={} phase=stream_begin start={} expected={} files={}",
            task.id, file.path, start, file.size, task.files.len()
        ));
        loop {
            if task.cancel.is_cancelled() {
                return StreamAttempt::Cancelled;
            }
            let next = match tokio::time::timeout(STREAM_IDLE_TIMEOUT, stream.next()).await {
                Ok(next) => next,
                Err(_) => {
                    crate::diagnostics::log(format!(
                        "download:stream_error task={} file={} url={} status={} category=timeout is_timeout=true error=等待数据超时 chain= written={}",
                        task.id, file.path, log_safe_url(request_url), status, written
                    ));
                    return StreamAttempt::Retry {
                        kind: StreamErrorKind::Timeout,
                        detail: "等待数据超时".to_string(),
                    };
                }
            };
            match next {
                None => break,
                Some(Err(err)) => {
                    let kind = classify_stream_error(&err);
                    crate::diagnostics::log(format!(
                        "download:stream_error task={} file={} url={} status={} category={} is_timeout={} error={} chain={} written={}",
                        task.id, file.path, log_safe_url(request_url), status,
                        kind.as_str(), err.is_timeout(), err, stream_error_chain(&err), written
                    ));
                    return StreamAttempt::Retry { kind, detail: err.to_string() };
                }
                Some(Ok(chunk)) => {
                    if let Err(e) = target.write_all(&chunk) {
                        crate::diagnostics::log(format!(
                            "download:write_error task={} file={} bytes={} error={}",
                            task.id, file.path, chunk.len(), e
                        ));
                        return StreamAttempt::Fatal(e.to_string());
                    }
                    written += chunk.len() as u64;

                    if let Some(counter) = self.progress.lock().expect("progress 污染")
                        .get_mut(&task.id)
                    {
                        counter.written = written;
                    }
                    if written.saturating_sub(last_progress) >= PROGRESS_STEP_BYTES
                        || last_at.elapsed() >= std::time::Duration::from_secs(1)
                    {
                        let reported = self.tasks.read().expect("tasks 污染")
                            .get(&task.id).map(|t| t.speed).unwrap_or(0);
                        let (disk_bytes, stat_us) = self.refresh_progress(task, um);
                        let window = written.saturating_sub(perf_written);
                        let window_elapsed = perf_at.elapsed();
                        if window_elapsed >= std::time::Duration::from_millis(500) {
                            let bps = if window_elapsed.as_secs_f64() > 0.0 {
                                (window as f64 / window_elapsed.as_secs_f64()) as u64
                            } else { 0 };
                            crate::diagnostics::log(format!(
                                "download:perf task={} file={} phase=stream window_bytes={} window_ms={} bytes_per_sec={} avg_bytes_per_sec={} disk_stat_us={} disk_bytes={} reported_speed={} written={}",
                                task.id, file.path, window, window_elapsed.as_millis(), bps,
                                (written as f64 / stream_started.elapsed().as_secs_f64()) as u64,
                                stat_us, disk_bytes, reported, written
                            ));
                            perf_at = std::time::Instant::now();
                            perf_written = written;
                        }
                        last_progress = written;
                        last_at = tokio::time::Instant::now();
                    }
                }
            }
        }
        let total_elapsed = stream_started.elapsed();
        crate::diagnostics::log(format!(
            "download:perf task={} file={} phase=stream_end bytes={} elapsed_ms={} bytes_per_sec={} chunks_approx={}",
            task.id, file.path, written, total_elapsed.as_millis(),
            if total_elapsed.as_secs_f64() > 0.0 { (written as f64 / total_elapsed.as_secs_f64()) as u64 } else { 0 },
            written / 16384
        ));
        if let Err(e) = target.flush() {
            return StreamAttempt::Fatal(e.to_string());
        }
        drop(target);

        let (verify, _cross_volume) = match finalize_download(
            part, final_path, file.size, file.sha.as_deref(), verify_enabled, None,
        ) {
            Ok(value) => value,
            Err(err) => {

                fail_cleanup(final_path, part);
                {
                    let mut tasks = self.tasks.write().expect("tasks 污染");
                    if let Some(t) = tasks.get_mut(&task.id) {
                        t.verify = VerifyState::Failed;
                    }
                }
                return StreamAttempt::Fatal(err);
            }
        };


        {
            let mut tasks = self.tasks.write().expect("tasks 污染");
            if let Some(t) = tasks.get_mut(&task.id) {
                t.verify = verify;
                if !fallback_error_msg.is_empty() {
                    t.error = fallback_error_msg;
                }
            }
        }
        StreamAttempt::Complete
    }

    fn emit_task_state(&self, id: Uuid) {
        if let Some(bus) = &self.bus {
            let snapshot = self.tasks.read().expect("tasks 污染")
                .get(&id).map(|t| t.snapshot());
            if let Some(task) = snapshot {


                let status = task.get("status").cloned().unwrap_or_else(|| json!(""));
                let engine = task.get("engine").cloned().unwrap_or_else(|| json!(""));
                let _ = bus.emit_raw(crate::events::KIND_TASK_STATE, json!({
                    "id": id.to_string(), "status": status, "engine": engine, "task": task,
                }));
            }
        }
    }

    fn emit_progress(&self, id: Uuid, task: &DownloadTask) {


        let fresh = self.tasks.read().expect("tasks 污染")
            .get(&id).cloned().unwrap_or_else(|| task.clone());


        let speed = self.speed.sample(id, fresh.downloaded);
        {
            let mut tasks = self.tasks.write().expect("tasks 污染");
            if let Some(t) = tasks.get_mut(&id) {
                t.speed = speed;
            }
        }
        if let Some(bus) = &self.bus {
            crate::diagnostics::log(format!(
                "download:progress task={} downloaded={} total={} percent={} speed={}",
                id, fresh.downloaded, fresh.total, fresh.percent(), speed
            ));
            let _ = bus.emit_progress(crate::events::ProgressPayload {
                id: id.to_string(),
                kind: fresh.kind.as_str().into(),
                downloaded: fresh.downloaded,
                total: fresh.total,
                percent: fresh.percent(),
                speed,
                engine: fresh.engine.key().into(),
            });
        }
    }

    fn commit_program(&self, task: &DownloadTask) -> Result<(), String> {
        let file = task.files.first().ok_or("程序任务缺少文件")?;
        let zip_path = self.root.join(&file.path);
        let spec = crate::engine::spec_for_key(task.engine.key());
        let exe = extract_program_zip(&zip_path, &self.root, spec.exe)?;
        let cli_dir = exe.parent().ok_or("解压路径无效")?;
        let result = commit_program_config(&self.store, task.engine, &task.version, cli_dir);
        if result.get("ok").and_then(|v| v.as_bool()) != Some(true) {
            return Err("保存配置失败".to_string());
        }
        if let Err(e) = cleanup_zip(&zip_path) {
            let pending = self.store.get("cleanup.pendingFiles", json!([]));
            let mut list = pending.as_array().cloned().unwrap_or_default();
            list.push(json!(zip_path.to_string_lossy().into_owned()));
            let _ = self.store.patch("cleanup", "pendingFiles", &json!(list));
            let _ = e;
        }
        if let Some(bus) = &self.bus {
            let _ = bus.emit_toast(crate::events::ToastPayload { message: RESTART_TOAST.into() });
        }
        Ok(())
    }

    fn commit_models(&self, task: &DownloadTask) -> Result<(), String> {
        let spec = crate::engine::spec_for_key(task.engine.key());
        let cfg = self.store.load();
        let root = super::models_task::engine_model_root_under(&self.root, &cfg, task.engine);
        let _ = plan_model_downloads(&task.files, &root, spec.tree_prefix)?;


        let group_names: Vec<String> = spec.groups.iter().map(|g| g.to_string()).collect();
        let installed = crate::update::resolver::ModelCatalog::install_status_engine(
            &root, task.engine.key(), &group_names,
        );
        let groups = serde_json::to_value(&installed).unwrap_or_else(|_| json!({}));
        let result = commit_model_config(&self.store, task.engine, &task.version, &groups);
        if result.get("ok").and_then(|v| v.as_bool()) != Some(true) {
            return Err("保存配置失败".to_string());
        }


        let runtime_patch = json!({
            "engines": {
                task.engine.key(): {
                    "runtimeState": {
                        "models": {
                            "status": "latest",
                            "local": task.version,
                            "revision": task.version,
                            "installed": true,
                            "installedGroups": groups,
                            "estimate": 0,
                            "estimateLabel": "0 B",
                            "note": "",
                        }
                    }
                }
            }
        });
        let _ = self.store.save(&runtime_patch);
        Ok(())
    }
}


pub fn mirror_url(url: &str, config: &Value) -> String {
    let mirror = config.get("updateManager").and_then(|u| u.get("githubMirror"));
    apply_github_mirror(url, mirror)
}


pub fn fail_cleanup(final_path: &std::path::Path, part: &std::path::Path) {
    cleanup_failed(final_path, part);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::DISCARD_MESSAGE;

    #[test]
    fn p06_speed_tracker_first_sample_zero_then_positive() {
        let tracker = SpeedTracker::default();
        let id = Uuid::new_v4();

        assert_eq!(tracker.sample(id, 0), 0);
        std::thread::sleep(SPEED_WINDOW + std::time::Duration::from_millis(100));
        let speed = tracker.sample(id, 1024 * 1024);
        assert!(speed > 0, "第二次采样速度必须为正，实际={}", speed);

        assert_eq!(tracker.sample(id, 0), 0);
    }

    #[test]
    fn p06_emit_progress_writes_positive_speed_into_snapshot() {
        let dir = std::env::temp_dir().join(format!("h3-p06-speed-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(ConfigStore::new(dir.join("config.json")));
        let mgr = DownloadManager::new(store, None, dir.clone());
        let task = DownloadTask::new(
            Uuid::new_v4(), crate::engine::Engine::Video, TaskKind::Models,
            "p06-speed", "v", vec![FileItem {
                name: "a.bin".into(), path: "a.bin".into(), url: "http://x/a".into(),
                size: 1_000_000, sha: None, version: None,
            }], vec![], false, false,
        );
        let id = task.id;
        mgr.tasks.write().unwrap().insert(id, task);


        mgr.tasks.write().unwrap().get_mut(&id).unwrap().downloaded = 0;
        let first = mgr.tasks.read().unwrap().get(&id).unwrap().clone();
        mgr.emit_progress(id, &first);
        assert_eq!(mgr.tasks.read().unwrap().get(&id).unwrap().speed, 0);

        std::thread::sleep(SPEED_WINDOW + std::time::Duration::from_millis(100));
        mgr.tasks.write().unwrap().get_mut(&id).unwrap().downloaded = 65_536;
        let snapshot_task = mgr.tasks.read().unwrap().get(&id).unwrap().clone();
        mgr.emit_progress(id, &snapshot_task);
        let speed = mgr.tasks.read().unwrap().get(&id).unwrap().speed;
        assert!(speed > 0, "emit_progress 必须算出正速度，实际={}", speed);
        let snap = mgr.tasks.read().unwrap().get(&id).unwrap().snapshot();
        assert_eq!(snap["speed"].as_i64().unwrap_or(0), speed);
        std::fs::remove_dir_all(&dir).ok();
    }


    #[test]
    fn p09_incremental_progress_matches_disk_and_resets() {
        let dir = std::env::temp_dir().join(format!("h3-p09-progress-{}", uuid::Uuid::new_v4()));
        let store = std::sync::Arc::new(ConfigStore::new(dir.join("config.json")));
        let mgr = DownloadManager::new(store, None, dir.clone());
        let files: Vec<FileItem> = [1000u64, 3000u64].iter().enumerate().map(|(i, size)| FileItem {
            name: format!("f{}.bin", i), path: format!("f{}.bin", i),
            url: format!("http://example/{}", i), size: *size, sha: None, version: None,
        }).collect();
        let task = DownloadTask::new(
            uuid::Uuid::new_v4(), crate::engine::Engine::Video, TaskKind::Program,
            "p09", "v", files, vec![], false, false,
        );
        let root = dir.clone();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("f0.bin"), vec![0u8; 1000]).unwrap();
        std::fs::write(root.join("f1.bin.part"), vec![0u8; 1200]).unwrap();
        let um = json!({});
        let disk = mgr.disk_downloaded(&task, &um);
        assert_eq!(disk, 2200);


        mgr.progress.lock().unwrap().insert(task.id, ProgressCounter {
            base: 1000, initial: 1200, written: 0,
        });
        assert_eq!(mgr.cached_downloaded(&task, &um), 2200);
        mgr.progress.lock().unwrap().get_mut(&task.id).unwrap().written = 800;
        assert_eq!(mgr.cached_downloaded(&task, &um), 3000);


        mgr.invalidate_progress(task.id);
        assert_eq!(mgr.cached_downloaded(&task, &um), disk);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn p06_speed_tracker_reset_clears_baseline() {
        let tracker = SpeedTracker::default();
        let id = Uuid::new_v4();
        assert_eq!(tracker.sample(id, 500), 0);
        tracker.reset(id);

        assert_eq!(tracker.sample(id, 900), 0);
    }

    #[test]
    fn d12_clamp_concurrency() {
        assert_eq!(clamp_concurrency(0), 1);
        assert_eq!(clamp_concurrency(1), 1);
        assert_eq!(clamp_concurrency(2), 2);
        assert_eq!(clamp_concurrency(4), 4);
        assert_eq!(clamp_concurrency(99), 4);
        assert_eq!(clamp_concurrency(-5), 1);
    }

    #[test]
    fn d_program_front_models_back() {
        let q = TaskQueue::default();
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let c = Uuid::new_v4();
        q.push_back(a);
        q.push_front(b);
        q.push_back(c);
        assert_eq!(q.pop(), Some(b));
        assert_eq!(q.pop(), Some(a));
        assert_eq!(q.pop(), Some(c));
        assert_eq!(q.pop(), None);
    }

    #[test]
    fn d_queue_remove_for_cancel() {
        let q = TaskQueue::default();
        let a = Uuid::new_v4();
        q.push_back(a);
        assert!(q.remove(a));
        assert!(q.is_empty());
    }

    #[test]
    fn d_active_count_excludes_terminal() {
        let dir = std::env::temp_dir().join(format!("h3-worker-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(ConfigStore::new(dir.join("config.json")));
        let mgr = DownloadManager::new(store, None, dir.clone());
        let t = DownloadTask::new(
            Uuid::new_v4(), crate::engine::Engine::Video, TaskKind::Models,
            "t", "v", vec![], vec![], false, false,
        );
        let id = t.id;
        mgr.tasks.write().unwrap().insert(id, t);
        assert_eq!(mgr.active_count(), 1);
        mgr.tasks.write().unwrap().get_mut(&id).unwrap().succeed();
        assert_eq!(mgr.active_count(), 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn d_discard_message_constant() {
        assert_eq!(DISCARD_MESSAGE, "已丢弃损坏的临时文件，将重新下载");
    }


    #[test]
    fn p0_enqueue_from_non_reactor_thread_does_not_panic() {
        let dir = std::env::temp_dir().join(format!("h3-worker-p0-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(ConfigStore::new(dir.join("config.json")));
        let mgr = Arc::new(DownloadManager::new(store, None, dir.clone()));
        let task = DownloadTask::new(
            Uuid::new_v4(), crate::engine::Engine::Video, TaskKind::Models,
            "P0 无 reactor 启动验证", "v", vec![], vec![], false, false,
        );
        let id = task.id;
        let worker_mgr = mgr.clone();
        let joined = std::thread::spawn(move || {

            assert!(
                tokio::runtime::Handle::try_current().is_err(),
                "测试线程必须无 reactor"
            );
            worker_mgr.enqueue(task);
            worker_mgr.cancel(id);
            id
        })
        .join();
        assert!(joined.is_ok(), "pump 在无 reactor 线程 panic：{:?}", joined.err());

        for _ in 0..40 {
            if mgr.running.load(Ordering::SeqCst) == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert_eq!(mgr.running.load(Ordering::SeqCst), 0, "worker 未正常退出");
        std::fs::remove_dir_all(&dir).ok();
    }


    #[test]
    fn p05_download_manager_drives_close_guard() {
        let dir = std::env::temp_dir().join(format!("h3-p05-busy-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(ConfigStore::new(dir.join("config.json")));
        let guard = Arc::new(crate::lifecycle::CloseGuardState::default());
        let mgr = DownloadManager::new(store, None, dir.clone())
            .with_busy_guard(guard.clone());
        let task = DownloadTask::new(
            Uuid::new_v4(), crate::engine::Engine::Video, TaskKind::Models,
            "p05-busy", "v", vec![], vec![], false, false,
        );
        let id = task.id;
        mgr.tasks.write().unwrap().insert(id, task);
        mgr.sync_busy_state();
        assert!(guard.is_busy(), "Queued 任务必须让关闭守卫 busy");
        assert!(mgr.cancel(id));
        assert!(!guard.is_busy(), "任务取消后 busy 必须清除");
        std::fs::remove_dir_all(&dir).ok();
    }


    #[test]
    fn p05_progress_equals_disk_bytes_and_never_early_100() {
        let dir = std::env::temp_dir().join(format!("h3-p05-progress-{}", uuid::Uuid::new_v4()));
        let store = Arc::new(ConfigStore::new(dir.join("config.json")));
        let mgr = DownloadManager::new(store, None, dir.clone());
        let sizes = [1000u64, 2000u64, 3000u64];
        let files: Vec<FileItem> = sizes.iter().enumerate().map(|(i, size)| FileItem {
            name: format!("f{}.bin", i), path: format!("f{}.bin", i),
            url: format!("http://example/{}", i), size: *size, sha: None, version: None,
        }).collect();
        let mut task = DownloadTask::new(
            Uuid::new_v4(), crate::engine::Engine::Video, TaskKind::Models, "p05", "v",
            files, vec![], false, false,
        );
        assert_eq!(task.total, 6000);
        let root = dir.join("models/h3");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("f0.bin"), vec![0u8; 1000]).unwrap();
        std::fs::write(root.join("f1.bin.part"), vec![0u8; 1000]).unwrap();

        let um = json!({});

        assert_eq!(mgr.disk_downloaded(&task, &um), 2000);
        task.downloaded = 2000;
        task.begin();
        assert_eq!(task.percent(), 33);
        assert!(task.percent() < 100);


        std::fs::write(root.join("f1.bin"), vec![0u8; 2000]).unwrap();
        std::fs::remove_file(root.join("f1.bin.part")).unwrap();
        std::fs::write(root.join("f2.bin.part"), vec![0u8; 1500]).unwrap();
        assert_eq!(mgr.disk_downloaded(&task, &um), 4500);


        std::fs::write(root.join("f2.bin"), vec![0u8; 3000]).unwrap();
        std::fs::remove_file(root.join("f2.bin.part")).unwrap();
        assert_eq!(mgr.disk_downloaded(&task, &um), 6000);
        task.downloaded = 6000;
        assert_eq!(task.percent(), 99);
        assert!(task.begin_verify());
        assert!(task.succeed());
        assert_eq!(task.percent(), 100);
        assert_eq!(task.downloaded, task.total);
        std::fs::remove_dir_all(&dir).ok();
    }


    #[tokio::test]
    #[ignore = "需要外网；3.0.9 下载速度根因取证"]
    async fn diag_download_speed() {
        use std::io::Write;
        use std::time::Instant;

        let rev = "899359548ebc3ed7b0b88b0ede2c16808693837f";
        let url = format!(
            "https://www.modelscope.cn/api/v1/models/nihuisyzl/h3-ncnn/repo?Revision={}&FilePath=h3/text_encoder/text_encoder.ncnn.bin",
            rev
        );
        let range = "bytes=0-20971519";
        let dir = std::env::temp_dir().join(format!("h3-perf-{}", uuid::Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&dir);
        let proxy = std::env::var("HTTPS_PROXY")
            .or_else(|_| std::env::var("https_proxy"))
            .unwrap_or_default();
        let ua = crate::constants::user_agent();
        println!("[PERF] env HTTPS_PROXY={} UA={}", proxy, ua);

        let mut cases: Vec<(&str, reqwest::Client)> = vec![
            (
                "production_sysproxy",
                reqwest::Client::builder()
                    .connect_timeout(CONNECT_TIMEOUT)
                    .build()
                    .expect("production client"),
            ),
            (
                "no_proxy",
                reqwest::Client::builder()
                    .connect_timeout(CONNECT_TIMEOUT)
                    .no_proxy()
                    .build()
                    .expect("no_proxy client"),
            ),
        ];
        if !proxy.trim().is_empty() {
            if let Ok(explicit) = reqwest::Proxy::all(&proxy) {
                cases.push((
                    "explicit_proxy",
                    reqwest::Client::builder()
                        .connect_timeout(CONNECT_TIMEOUT)
                        .proxy(explicit)
                        .build()
                        .expect("explicit proxy client"),
                ));
            }
        }
        cases.push((
            "production_http1",
            reqwest::Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .http1_only()
                .build()
                .expect("http1 client"),
        ));

        for (label, client) in cases {
            let started = Instant::now();
            let request = client.get(&url)
                .header("Accept", "*/*")
                .header("User-Agent", &ua)
                .header("Range", range);
            let response = match request.send().await {
                Ok(response) => response,
                Err(err) => {
                    println!("[PERF] {} send_error={} chain={}", label, err, error_chain(&err));
                    continue;
                }
            };
            let ttfb = started.elapsed();
            let status = response.status().as_u16();
            let version = format!("{:?}", response.version());
            let final_host = response.url().host_str().unwrap_or("").to_string();
            let mut stream = response.bytes_stream();
            let part = dir.join(format!("{}.part", label));
            let mut target = match std::fs::File::create(&part) {
                Ok(file) => file,
                Err(err) => {
                    println!("[PERF] {} file_error={}", label, err);
                    continue;
                }
            };
            let mut bytes = 0u64;
            let mut chunks = 0u32;
            let mut max_chunk = 0usize;
            loop {
                match tokio::time::timeout(STREAM_IDLE_TIMEOUT, stream.next()).await {
                    Ok(Some(Ok(chunk))) => {
                        bytes += chunk.len() as u64;
                        chunks += 1;
                        max_chunk = max_chunk.max(chunk.len());
                        if let Err(err) = target.write_all(&chunk) {
                            println!("[PERF] {} write_error={}", label, err);
                            break;
                        }
                    }
                    Ok(Some(Err(err))) => {
                        println!("[PERF] {} stream_error={} chain={}", label, err, error_chain(&err));
                        break;
                    }
                    Ok(None) => break,
                    Err(_) => {
                        println!("[PERF] {} idle_timeout", label);
                        break;
                    }
                }
            }
            let elapsed = started.elapsed();
            let mbps = if elapsed.as_secs_f64() > 0.0 {
                bytes as f64 / elapsed.as_secs_f64() / 1_000_000.0
            } else {
                0.0
            };
            println!(
                "[PERF] {} status={} http={} host={} ttfb={:?} bytes={} chunks={} max_chunk={} elapsed={:?} MBps={:.3}",
                label, status, version, final_host, ttfb, bytes, chunks, max_chunk, elapsed, mbps
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }


    #[tokio::test]
    #[ignore = "需要外网；3.0.9 速度显示根因取证"]
    async fn diag_manager_reported_speed() {
        let dir = std::env::temp_dir().join(format!("h3-perf-mgr-{}", uuid::Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&dir);
        let store = std::sync::Arc::new(ConfigStore::new(dir.join("config.json")));
        let _ = store.patch("updateManager", "download", &json!({"verifySha256": false}));
        let mgr = std::sync::Arc::new(DownloadManager::new(store, None, dir.clone()));
        let rev = "899359548ebc3ed7b0b88b0ede2c16808693837f";
        let url = format!(
            "https://www.modelscope.cn/api/v1/models/nihuisyzl/h3-ncnn/repo?Revision={}&FilePath=h3/text_encoder/text_encoder.ncnn.bin",
            rev
        );
        let task = DownloadTask::new(
            uuid::Uuid::new_v4(), crate::engine::Engine::Video, TaskKind::Models,
            "perf", "v",
            vec![crate::download::state::FileItem {
                name: "text_encoder.ncnn.bin".into(),
                path: "text_encoder/text_encoder.ncnn.bin".into(),
                url, size: 48_760_884_200, sha: None, version: None,
            }],
            vec![], false, false,
        );
        let id = task.id;
        println!("[MGR] task={} dir={}", id, dir.display());
        mgr.enqueue(task);
        let started = std::time::Instant::now();
        let deadline = started + std::time::Duration::from_secs(20);
        let mut last_bytes = 0u64;
        while std::time::Instant::now() < deadline {
            let (status, downloaded, speed) = {
                let tasks = mgr.tasks.read().unwrap();
                tasks.get(&id)
                    .map(|t| (t.status.as_str().to_string(), t.downloaded, t.speed))
                    .unwrap_or(("<none>".into(), 0, 0))
            };
            let part = dir.join("models/h3/text_encoder/text_encoder.ncnn.bin.part");
            let part_len = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            println!(
                "[MGR] elapsed={:?} status={} task_downloaded={} task_speed={} part_len={} delta={}",
                started.elapsed(), status, downloaded, speed, part_len,
                part_len.saturating_sub(last_bytes)
            );
            last_bytes = part_len;
            if part_len >= 20_000_000 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
        }
        mgr.cancel(id);
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        println!("[MGR] log={}", crate::diagnostics::log_path().display());
        println!("[MGR] kept for inspection: {}", dir.display());
    }


    #[tokio::test]
    #[ignore = "需要外网；3.0.9 双任务并发速度取证"]
    async fn diag_two_task_speed() {
        let dir = std::env::temp_dir().join(format!("h3-perf-two-{}", uuid::Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&dir);
        let store = std::sync::Arc::new(ConfigStore::new(dir.join("config.json")));
        let _ = store.patch("updateManager", "download", &json!({"verifySha256": false}));
        let _ = store.patch("download", "maxConcurrent", &json!(2));
        let mgr = std::sync::Arc::new(DownloadManager::new(store, None, dir.clone()));
        let cases = [
            (
                "video",
                crate::engine::Engine::Video,
                "https://www.modelscope.cn/api/v1/models/nihuisyzl/h3-ncnn/repo?Revision=899359548ebc3ed7b0b88b0ede2c16808693837f&FilePath=h3/text_encoder/text_encoder.ncnn.bin",
                "models/h3/text_encoder/text_encoder.ncnn.bin.part",
            ),
            (
                "image",
                crate::engine::Engine::Image,
                "https://www.modelscope.cn/api/v1/models/nihuisyzl/h3-image-ncnn/repo?Revision=ca66511e5d24430c354c6d2c4295c40c4fb70c8a&FilePath=h3image/text_encoder/text_encoder.ncnn.bin",
                "models/h3image/text_encoder/text_encoder.ncnn.bin.part",
            ),
        ];
        let mut ids = Vec::new();
        for (label, engine, url, rel) in cases {
            let task = DownloadTask::new(
                uuid::Uuid::new_v4(), engine, TaskKind::Models, label, "v",
                vec![crate::download::state::FileItem {
                    name: "text_encoder.ncnn.bin".into(),
                    path: "text_encoder/text_encoder.ncnn.bin".into(),
                    url: url.to_string(), size: 48_760_884_200, sha: None, version: None,
                }],
                vec![], false, false,
            );
            ids.push((label, task.id, dir.join(rel)));
            mgr.enqueue(task);
        }
        let started = std::time::Instant::now();
        let mut previous: Vec<(u64, u64, std::time::Instant)> =
            ids.iter().map(|_| (0, 0, started)).collect();
        while started.elapsed() < std::time::Duration::from_secs(12) {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            for (index, (label, id, part)) in ids.iter().enumerate() {
                let part_len = std::fs::metadata(part).map(|m| m.len()).unwrap_or(0);
                let (speed, shown) = {
                    let tasks = mgr.tasks.read().unwrap();
                    tasks.get(id).map(|t| (t.speed, t.downloaded)).unwrap_or((0, 0))
                };
                let (prev_len, _, prev_at) = previous[index];
                let real_bps = if prev_at.elapsed().as_secs_f64() > 0.0 {
                    (part_len.saturating_sub(prev_len) as f64 / prev_at.elapsed().as_secs_f64()) as i64
                } else { 0 };
                println!(
                    "[TWO] {} real_bps={} reported_bps={} part_len={} task_downloaded={}",
                    label, real_bps, speed, part_len, shown
                );
                previous[index] = (part_len, shown, std::time::Instant::now());
            }
        }
        for (_, id, _) in &ids { mgr.cancel(*id); }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        println!("[TWO] kept for inspection: {}", dir.display());
    }


    fn error_chain(err: &(dyn std::error::Error + 'static)) -> String {
        let mut parts = Vec::new();
        let mut current = Some(err);
        while let Some(e) = current {
            parts.push(e.to_string());
            current = e.source();
        }
        parts.join(" <- ")
    }

    #[tokio::test]
    #[ignore = "需要外网；3.0.5 error decoding response body 根因取证"]
    async fn diag_stream_timeout() {
        let url = "https://github.com/nihui/h3image-ncnn-vulkan/releases/download/20261118/h3image-ncnn-vulkan-20261118-windows.zip";
        let cases: [(&str, Result<reqwest::Client, reqwest::Error>); 2] = [
            ("production_30s_total", reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30)).build()),
            ("fixed_no_total", reqwest::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(15)).build()),
        ];
        for (label, built) in cases {
            let client = match built {
                Ok(client) => client,
                Err(err) => { println!("[DIAG] {} build_error={}", label, err); continue; }
            };
            let started = std::time::Instant::now();
            let request = client.get(url).header("User-Agent", crate::constants::user_agent());
            let response = match request.send().await {
                Ok(response) => response,
                Err(err) => {
                    println!("[DIAG] {} send_error={} is_timeout={} chain={}",
                        label, err, err.is_timeout(), error_chain(&err));
                    continue;
                }
            };
            let headers: Vec<String> = response.headers().iter()
                .map(|(k, v)| format!("{}={}", k.as_str(), v.to_str().unwrap_or("")))
                .collect();
            println!("[DIAG] {} status={} elapsed={:?} headers={:?}",
                label, response.status(), started.elapsed(), headers);
            let mut stream = response.bytes_stream();
            let mut bytes = 0u64;
            let mut chunks = 0u32;
            loop {
                match tokio::time::timeout(std::time::Duration::from_secs(20), stream.next()).await {
                    Err(_) => {
                        println!("[DIAG] {} idle_timeout bytes={} chunks={} elapsed={:?}",
                            label, bytes, chunks, started.elapsed());
                        break;
                    }
                    Ok(None) => {
                        println!("[DIAG] {} done bytes={} chunks={} elapsed={:?}",
                            label, bytes, chunks, started.elapsed());
                        break;
                    }
                    Ok(Some(Err(err))) => {
                        println!("[DIAG] {} stream_error bytes={} chunks={} elapsed={:?} error={} is_timeout={} chain={}",
                            label, bytes, chunks, started.elapsed(), err, err.is_timeout(), error_chain(&err));
                        break;
                    }
                    Ok(Some(Ok(chunk))) => {
                        bytes += chunk.len() as u64;
                        chunks += 1;
                    }
                }
            }
        }
    }
}
