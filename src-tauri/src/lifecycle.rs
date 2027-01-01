

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::json;
use tauri::{AppHandle, ExitRequestApi, State};
use uuid::Uuid;

use crate::events::{UiCommand, UiCommandPayload};
use crate::AppState;


pub const CLOSE_DEADLINE: Duration = Duration::from_secs(10);


#[derive(Debug)]
pub struct CloseGuardState {
    busy: AtomicBool,

    process_busy: AtomicBool,
    download_busy: AtomicBool,
    pending: Mutex<Option<(String, Instant)>>,
    force_exit: AtomicBool,
}

impl Default for CloseGuardState {
    fn default() -> Self {
        Self {
            busy: AtomicBool::new(false),
            process_busy: AtomicBool::new(false),
            download_busy: AtomicBool::new(false),
            pending: Mutex::new(None),
            force_exit: AtomicBool::new(false),
        }
    }
}

impl CloseGuardState {

    pub fn set_busy(&self, value: bool) {

        if !value {
            self.process_busy.store(false, Ordering::SeqCst);
            self.download_busy.store(false, Ordering::SeqCst);
        }
        self.store_busy(value);
    }


    pub fn set_process_busy(&self, value: bool) {
        self.process_busy.store(value, Ordering::SeqCst);
        self.refresh_busy();
    }


    pub fn set_download_busy(&self, value: bool) {
        self.download_busy.store(value, Ordering::SeqCst);
        self.refresh_busy();
    }


    fn refresh_busy(&self) {
        let combined = self.process_busy.load(Ordering::SeqCst)
            || self.download_busy.load(Ordering::SeqCst);
        self.store_busy(combined);
    }

    fn store_busy(&self, value: bool) {
        let previous = self.busy.swap(value, Ordering::SeqCst);
        if previous != value {
            crate::diagnostics::log(format!(
                "close_guard:busy_changed busy={} process={} download={}",
                value,
                self.process_busy.load(Ordering::SeqCst),
                self.download_busy.load(Ordering::SeqCst)
            ));
        }
    }


    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }


    pub fn should_force_exit(&self) -> bool {
        self.force_exit.load(Ordering::SeqCst)
    }


    pub fn allow_force_exit(&self) {
        self.force_exit.store(true, Ordering::SeqCst);
    }


    pub fn begin_confirm(&self, token: String) {
        if let Ok(mut guard) = self.pending.lock() {
            *guard = Some((token, Instant::now()));
        }
    }

    fn take_if_matches(&self, token: &str) -> bool {
        if let Ok(mut guard) = self.pending.lock() {
            let matched = guard
                .as_ref()
                .is_some_and(|(pending, at)| pending == token && at.elapsed() < CLOSE_DEADLINE);
            if matched {
                *guard = None;
            }
            matched
        } else {
            false
        }
    }


    pub fn confirm(&self, token: &str) -> bool {
        if self.take_if_matches(token) {
            self.force_exit.store(true, Ordering::SeqCst);
            true
        } else {
            false
        }
    }


    pub fn cancel(&self, token: &str) -> bool {
        self.take_if_matches(token)
    }


    pub fn expire_stale(&self) {
        if let Ok(mut guard) = self.pending.lock() {
            let stale = guard
                .as_ref()
                .is_some_and(|(_, at)| at.elapsed() >= CLOSE_DEADLINE);
            if stale {
                *guard = None;
            }
        }
    }
}


pub fn emit_close_confirm(state: &AppState) {
    let guard = &state.close_guard;
    guard.expire_stale();
    let token = Uuid::new_v4().to_string();
    guard.begin_confirm(token.clone());
    let _ = state.bus.emit_ui_command(UiCommandPayload {
        cmd: UiCommand::CloseConfirm,
        token,
        tray_available: Some(state.tray_available.load(Ordering::SeqCst)),
    });
}

/// 统一退出前清理：终止 CLI 进程树并释放 PathProxy 临时文件，保存队列/下载快照，
/// 同时避免队列驱动在退出过程中重新启动下一个任务。
pub fn prepare_exit(state: &AppState) {
    let killed = state.process.shutdown_for_exit();
    state.close_guard.set_process_busy(false);
    state.queue.persist_now();
    state.downloader.persist_now();
    crate::diagnostics::log(format!("exit:prepare killed_process={}", killed));
}


pub fn on_exit_requested(app: &AppHandle, api: &ExitRequestApi, state: &AppState) {
    let guard = &state.close_guard;
    guard.expire_stale();
    crate::diagnostics::log(format!(
        "run:event ExitRequested busy={} force_exit={} process={} download={}",
        guard.is_busy(), guard.should_force_exit(),
        guard.process_busy.load(Ordering::SeqCst),
        guard.download_busy.load(Ordering::SeqCst)
    ));
    if guard.should_force_exit() || !guard.is_busy() {
        return;
    }
    api.prevent_exit();
    if let Ok(mutex) = guard.pending.lock() {
        if mutex.is_some() {
            return;
        }
    }
    let token = Uuid::new_v4().to_string();
    guard.begin_confirm(token.clone());
    let _ = state.bus.emit_ui_command(UiCommandPayload {
        cmd: UiCommand::CloseConfirm,
        token,
        tray_available: Some(state.tray_available.load(Ordering::SeqCst)),
    });
    let _ = app;
}


pub fn startup_cleanup_pending_files() -> (usize, usize) {
    crate::bootstrap::webview2::cleanup_pending_files()
}


pub fn cleanup_pending_files_with(store: &crate::config::store::ConfigStore) -> (usize, usize) {
    let root = store.load();
    let pending = root
        .get("updateManager")
        .and_then(|u| u.get("cleanup"))
        .and_then(|c| c.get("pendingFiles"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if pending.is_empty() {
        return (0, 0);
    }
    let mut remaining = Vec::new();
    let mut removed = 0usize;
    for value in &pending {
        if let Some(path) = value.as_str() {
            let file = std::path::PathBuf::from(path);
            if file.is_file() {
                if std::fs::remove_file(&file).is_ok() {
                    removed += 1;
                } else {
                    remaining.push(value.clone());
                }
            }

        }
    }
    if remaining.len() != pending.len() {

        let _ = store.patch("cleanup", "pendingFiles", &json!(remaining));
    }
    (removed, remaining.len())
}


#[tauri::command(rename = "setBusy")]
pub fn set_busy(busy: bool, state: State<'_, AppState>) -> serde_json::Value {
    state.close_guard.set_busy(busy);
    json!({"ok": true, "busy": busy})
}


#[tauri::command(rename = "confirmForceClose")]
pub fn confirm_force_close(
    token: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> serde_json::Value {
    if state.close_guard.confirm(&token) {
        crate::diagnostics::log("lifecycle:force_close confirmed");
        prepare_exit(state.inner());
        app.exit(0);
        json!({"ok": true})
    } else {
        json!({"ok": false, "errors": ["确认已过期或令牌无效"]})
    }
}


#[tauri::command(rename = "confirmCloseCancel")]
pub fn confirm_close_cancel(token: String, state: State<'_, AppState>) -> serde_json::Value {
    if state.close_guard.cancel(&token) {
        let _ = state.bus.emit_ui_command(UiCommandPayload {
            cmd: UiCommand::DismissConfirm,
            token: token.clone(),
            tray_available: None,
        });
        json!({"ok": true})
    } else {
        json!({"ok": false, "errors": ["确认已过期或令牌无效"]})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_force_exit_bypasses_close_guard() {
        let guard = CloseGuardState::default();
        guard.set_busy(true);
        assert!(!guard.should_force_exit());
        guard.allow_force_exit();
        assert!(guard.should_force_exit());
        assert!(guard.is_busy(), "强制退出标志不影响任务状态");
    }

    #[test]
    fn idle_app_never_blocks_exit() {
        let guard = CloseGuardState::default();
        assert!(!guard.is_busy());
        assert!(!guard.should_force_exit());
    }

    #[test]
    fn busy_guard_confirm_and_cancel_are_one_shot() {
        let guard = CloseGuardState::default();
        guard.set_busy(true);
        guard.begin_confirm("token-1".to_string());
        assert!(guard.confirm("token-1"));
        assert!(guard.should_force_exit());
        assert!(!guard.confirm("token-1"), "同一 token 不可复用");
        assert!(!guard.cancel("token-1"));
    }

    #[test]
    fn cancel_keeps_app_running() {
        let guard = CloseGuardState::default();
        guard.set_busy(true);
        guard.begin_confirm("token-2".to_string());
        assert!(guard.cancel("token-2"));
        assert!(!guard.should_force_exit());
        assert!(guard.is_busy(), "取消不清除 busy，任务仍在跑");
    }

    #[test]
    fn set_busy_toggles_both_ways() {
        let guard = CloseGuardState::default();
        guard.set_busy(true);
        assert!(guard.is_busy());
        guard.set_busy(false);
        assert!(!guard.is_busy());
    }


    #[test]
    fn p05_download_and_process_busy_are_independent() {
        let guard = CloseGuardState::default();
        guard.set_download_busy(true);
        assert!(guard.is_busy(), "有活动下载任务时关闭必须确认");
        guard.set_process_busy(true);
        guard.set_download_busy(false);
        assert!(guard.is_busy(), "进程仍在跑，busy 不得被下载完成清掉");
        guard.set_process_busy(false);
        assert!(!guard.is_busy(), "两路都空闲后才可直接关闭");
        guard.set_download_busy(true);
        guard.set_busy(false);
        assert!(!guard.is_busy(), "兼容入口 set_busy(false) 清掉所有来源");
    }

    #[test]
    fn deadline_matches_python_ten_seconds() {
        assert_eq!(CLOSE_DEADLINE, Duration::from_secs(10));
    }

    #[test]
    fn pending_files_cleanup_removes_and_keeps_failed() {
        use crate::config::store::ConfigStore;
        let dir = std::env::temp_dir().join(format!("h3-pending-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.json");
        let store = ConfigStore::new(&config_path);


        let f1 = dir.join("old-installer.exe");
        let f2 = dir.join("old-installer.exe.part");
        std::fs::write(&f1, b"x").unwrap();
        std::fs::write(&f2, b"x").unwrap();
        let missing = dir.join("already-gone.zip").to_string_lossy().into_owned();

        let um = json!({"cleanup": {"pendingFiles": [
            f1.to_string_lossy(), f2.to_string_lossy(), missing.clone()
        ]}});
        store.save(&um);
        assert!(store
            .load()["updateManager"]["cleanup"]["pendingFiles"]
            .as_array()
            .unwrap()
            .len()
            == 3);

        let (removed, remaining) = cleanup_pending_files_with(&store);
        assert_eq!(removed, 2, "两个存在文件被删除");
        assert_eq!(remaining, 0, "不存在路径被丢弃，无遗留");
        assert!(!f1.exists() && !f2.exists(), "文件确实被删");
        assert_eq!(
            store.load()["updateManager"]["cleanup"]["pendingFiles"],
            json!([]),
            "回写为空列表"
        );


        let (removed2, remaining2) = cleanup_pending_files_with(&store);
        assert_eq!((removed2, remaining2), (0, 0));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
