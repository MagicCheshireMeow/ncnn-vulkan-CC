

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::json;
use uuid::Uuid;

use crate::engine::Engine;


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    Program,
    Models,
}

impl TaskKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TaskKind::Program => "program",
            TaskKind::Models => "models",
        }
    }


    pub fn from_str(raw: &str) -> Self {
        match raw {
            "program" => TaskKind::Program,
            _ => TaskKind::Models,
        }
    }
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskStatus {
    Queued,
    Active,
    Verifying,
    Succeeded,
    Failed,
    Cancelled,
}

impl TaskStatus {

    pub fn is_terminal(self) -> bool {
        matches!(self, TaskStatus::Succeeded | TaskStatus::Failed | TaskStatus::Cancelled)
    }


    pub fn counts_as_active(self) -> bool {
        !self.is_terminal()
    }

    pub fn as_str(self) -> &'static str {
        match self {
            TaskStatus::Queued => "queued",
            TaskStatus::Active => "active",
            TaskStatus::Verifying => "verifying",
            TaskStatus::Succeeded => "succeeded",
            TaskStatus::Failed => "failed",
            TaskStatus::Cancelled => "cancelled",
        }
    }


    pub fn from_str(raw: &str) -> Self {
        match raw {
            "active" => TaskStatus::Active,
            "verifying" => TaskStatus::Verifying,
            "succeeded" => TaskStatus::Succeeded,
            "failed" => TaskStatus::Failed,
            "cancelled" => TaskStatus::Cancelled,
            _ => TaskStatus::Queued,
        }
    }

}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyState {
    None,
    Skipped,
    Pending,
    Ok,
    Failed,
}

impl VerifyState {
    pub fn as_str(self) -> &'static str {
        match self {
            VerifyState::None => "none",
            VerifyState::Skipped => "skipped",
            VerifyState::Pending => "pending",
            VerifyState::Ok => "ok",
            VerifyState::Failed => "failed",
        }
    }


    pub fn from_str(raw: &str) -> Self {
        match raw {
            "skipped" => VerifyState::Skipped,
            "pending" => VerifyState::Pending,
            "ok" => VerifyState::Ok,
            "failed" => VerifyState::Failed,
            _ => VerifyState::None,
        }
    }
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileItem {
    pub name: String,
    pub path: String,
    pub url: String,
    pub size: u64,
    pub sha: Option<String>,
    pub version: Option<String>,
}


#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn fire(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}


#[derive(Debug, Clone)]
pub struct DownloadTask {
    pub id: Uuid,
    pub engine: Engine,
    pub kind: TaskKind,
    pub label: String,
    pub version: String,
    pub files: Vec<FileItem>,
    pub total: u64,
    pub downloaded: u64,

    pub speed: i64,
    pub status: TaskStatus,
    pub verify: VerifyState,
    pub workflows: Vec<String>,
    pub video_ref: bool,
    pub full: bool,
    pub attempt: u8,
    pub error: String,
    pub cancel: CancelToken,
}

impl DownloadTask {

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: Uuid,
        engine: Engine,
        kind: TaskKind,
        label: impl Into<String>,
        version: impl Into<String>,
        files: Vec<FileItem>,
        workflows: Vec<String>,
        video_ref: bool,
        full: bool,
    ) -> Self {
        let total = files.iter().map(|f| f.size).sum();
        Self {
            id,
            engine,
            kind,
            label: label.into(),
            version: version.into(),
            files,
            total,
            downloaded: 0,
            speed: 0,
            status: TaskStatus::Queued,
            verify: VerifyState::None,
            workflows,
            video_ref,
            full,
            attempt: 0,
            error: String::new(),
            cancel: CancelToken::new(),
        }
    }


    pub fn begin(&mut self) -> bool {
        if self.status == TaskStatus::Queued {
            self.status = TaskStatus::Active;
            true
        } else {
            false
        }
    }


    pub fn begin_verify(&mut self) -> bool {
        if self.status == TaskStatus::Active {
            self.status = TaskStatus::Verifying;
            true
        } else {
            false
        }
    }


    pub fn succeed(&mut self) -> bool {
        if self.status.is_terminal() {
            return false;
        }
        self.status = TaskStatus::Succeeded;
        self.error.clear();
        true
    }


    pub fn fail(&mut self, message: impl Into<String>) -> bool {
        if self.status.is_terminal() && self.status != TaskStatus::Cancelled {
            return false;
        }
        self.status = TaskStatus::Failed;
        self.error = message.into();
        true
    }


    pub fn cancel(&mut self) -> bool {
        self.cancel.fire();
        if self.status.is_terminal() {
            return false;
        }
        self.status = TaskStatus::Cancelled;
        true
    }


    pub fn retry(&mut self, part_bytes: u64) -> bool {
        if !self.status.is_terminal() {
            return false;
        }
        self.status = TaskStatus::Queued;
        self.downloaded = part_bytes;
        self.speed = 0;
        self.attempt = 0;
        self.verify = VerifyState::None;
        self.error.clear();
        self.cancel = CancelToken::new();
        true
    }


    pub fn percent(&self) -> u32 {
        if self.total == 0 {
            return 0;
        }
        let value = ((self.downloaded * 100) / self.total).min(100) as u32;
        if self.status != TaskStatus::Succeeded && value >= 100 {
            99
        } else {
            value
        }
    }


    pub fn snapshot(&self) -> serde_json::Value {
        json!({
            "id": self.id.to_string(),


            "status": self.status.as_str(),
            "kind": self.kind.as_str(),
            "version": self.version,
            "label": self.label,
            "downloaded": self.downloaded,
            "total": self.total,
            "percent": self.percent(),

            "speed": self.speed,
            "attempt": self.attempt,
            "error": self.error,
            "source": "",
            "verify": self.verify.as_str(),
            "engine": self.engine.key(),
        })
    }
}


pub fn safe_join(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let rel = Path::new(relative);
    if rel.is_absolute() {
        return Err(format!("拒绝绝对路径: {}", relative));
    }
    for component in rel.components() {
        match component {
            Component::ParentDir => return Err(format!("拒绝路径穿越: {}", relative)),


            Component::RootDir | Component::Prefix(_) => {
                return Err(format!("拒绝绝对路径: {}", relative));
            }
            _ => {}
        }
    }
    Ok(root.join(rel))
}


pub fn normalize_write_key(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let normalized = path
            .to_string_lossy()
            .replace('/', "\\")
            .to_ascii_lowercase();
        PathBuf::from(normalized)
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}


#[derive(Debug, Default)]
pub struct WriteGuard {
    held: std::sync::Mutex<HashSet<PathBuf>>,
}

impl WriteGuard {

    pub fn try_acquire(&self, path: &Path) -> bool {
        let mut set = self.held.lock().expect("WriteGuard 被污染");
        set.insert(normalize_write_key(path))
    }


    pub fn release(&self, path: &Path) {
        let mut set = self.held.lock().expect("WriteGuard 被污染");
        set.remove(&normalize_write_key(path));
    }
}


pub type TaskMap = HashMap<Uuid, DownloadTask>;

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> DownloadTask {
        DownloadTask::new(
            Uuid::nil(),
            Engine::Video,
            TaskKind::Program,
            "t",
            "v1",
            vec![FileItem {
                name: "a".into(), path: "a".into(), url: "http://x/a".into(),
                size: 100, sha: None, version: None,
            }],
            vec![], false, false,
        )
    }

    #[test]
    fn d_status_transitions() {
        let mut t = task();
        assert_eq!(t.status, TaskStatus::Queued);
        assert!(t.begin());
        assert!(!t.begin());
        assert!(t.begin_verify());
        assert!(t.succeed());
        assert!(!t.fail("late"));
        assert_eq!(t.status, TaskStatus::Succeeded);
    }

    #[test]
    fn d_cancel_and_retry_semantics() {
        let mut t = task();
        t.begin();
        assert!(t.cancel());
        assert!(t.cancel.is_cancelled());
        assert!(!t.begin_verify());
        assert!(t.retry(42));
        assert_eq!(t.status, TaskStatus::Queued);
        assert_eq!(t.downloaded, 42);
        assert_eq!(t.attempt, 0);
        assert!(!t.cancel.is_cancelled());
    }

    #[test]
    fn d_active_count_semantics() {
        let mut t = task();
        assert!(t.status.counts_as_active());
        t.begin();
        assert!(t.status.counts_as_active());
        t.begin_verify();
        assert!(t.status.counts_as_active());
        t.succeed();
        assert!(!t.status.counts_as_active());
    }

    #[test]
    fn d15_safe_join_rejects_traversal() {
        let root = Path::new("C:/app");
        assert!(safe_join(root, "models/a.ncnn").is_ok());
        assert!(safe_join(root, "../evil").is_err());
        assert!(safe_join(root, "a/../../b").is_err());
        assert!(safe_join(root, "C:/evil").is_err());

        assert!(safe_join(root, "/evil").is_err());
        assert!(safe_join(root, "\\evil").is_err());
        assert!(safe_join(root, "C:evil").is_err());
    }

    #[test]
    fn v3511_write_guard_normalizes_windows_case_and_slash() {
        let guard = WriteGuard::default();
        assert!(guard.try_acquire(Path::new("C:/App/Models/x.bin")));
        #[cfg(windows)]
        {
            assert!(!guard.try_acquire(Path::new("c:\\app\\models\\X.BIN")));
            guard.release(Path::new("c:\\app\\models\\X.BIN"));
            assert!(guard.try_acquire(Path::new("c:\\app\\models\\X.BIN")));
        }
        guard.release(Path::new("C:/App/Models/x.bin"));
    }

    #[test]
    fn d_write_guard_single_writer() {
        let guard = WriteGuard::default();
        let path = Path::new("C:/app/x.part");
        assert!(guard.try_acquire(path));
        assert!(!guard.try_acquire(path));
        guard.release(path);
        assert!(guard.try_acquire(path));
    }

    #[test]
    fn d_percent_and_snapshot() {
        let mut t = task();
        assert_eq!(t.percent(), 0);
        t.downloaded = 50;
        assert_eq!(t.percent(), 50);
        t.downloaded = 500;
        assert_eq!(t.percent(), 99, "3.0.5：未 succeed 时不得显示 100%");
        assert!(t.succeed());
        assert_eq!(t.percent(), 100, "3.0.5：成功后才是完整进度");
        let snap = t.snapshot();
        assert_eq!(snap["status"], "succeeded");
        assert_eq!(snap["percent"], 100);
        assert_eq!(snap["kind"], "program");
        assert_eq!(snap["engine"], "video");
    }
}
