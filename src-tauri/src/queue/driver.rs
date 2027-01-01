use std::sync::atomic::Ordering;
use std::sync::{Condvar, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::AppState;

/// 隐藏到托盘后 WebView2 可能节流/挂起前端定时器；心跳超过该阈值即由后端接管队列续跑。
pub const TAKEOVER_AFTER: Duration = Duration::from_secs(3);
const POLL_INTERVAL: Duration = Duration::from_millis(250);

static SIGNAL: OnceLock<(std::sync::Mutex<u64>, Condvar)> = OnceLock::new();

fn signal() -> &'static (std::sync::Mutex<u64>, Condvar) {
    SIGNAL.get_or_init(|| (std::sync::Mutex::new(0), Condvar::new()))
}

pub fn notify() {
    let (lock, cv) = signal();
    if let Ok(mut generation) = lock.lock() {
        *generation = generation.wrapping_add(1);
        cv.notify_all();
    }
}

fn wait_for_signal(timeout: Duration) {
    let (lock, cv) = signal();
    let Ok(generation) = lock.lock() else {
        std::thread::sleep(timeout);
        return;
    };
    let _ = cv.wait_timeout(generation, timeout);
}

pub fn takeover_due(active: bool, heartbeat_elapsed: Duration, has_work: bool) -> bool {
    active || (has_work && heartbeat_elapsed >= TAKEOVER_AFTER)
}

pub fn spawn(app: AppHandle) {
    let spawned = std::thread::Builder::new()
        .name("h3-queue-driver".to_string())
        .spawn(move || loop {
            if let Some(state) = app.try_state::<AppState>() {
                drive_once(state.inner());
            }
            wait_for_signal(POLL_INTERVAL);
        });
    if let Err(error) = spawned {
        crate::diagnostics::log(format!("queue:driver spawn_failed={}", error));
    } else {
        crate::diagnostics::log("queue:driver spawned");
    }
}

fn heartbeat_elapsed(state: &AppState) -> Duration {
    state
        .ui_heartbeat
        .lock()
        .ok()
        .map(|heartbeat| heartbeat.elapsed())
        .unwrap_or(TAKEOVER_AFTER)
}

pub fn drive_once(state: &AppState) {
    if state.process.is_exiting() {
        return;
    }
    let running_process = state.process.is_running();
    let running_task = state.queue.running_info();
    let runnable = state.queue.has_runnable();
    let has_work = running_process || running_task.is_some() || runnable;
    let active = state.queue_driver_active.load(Ordering::SeqCst);
    let elapsed = heartbeat_elapsed(state);
    if !takeover_due(active, elapsed, has_work) {
        return;
    }
    if !active {
        state.queue_driver_active.store(true, Ordering::SeqCst);
        crate::diagnostics::log(format!(
            "queue:driver takeover heartbeat_ms={} running_process={} running_task={} runnable={}",
            elapsed.as_millis(),
            running_process,
            running_task.is_some(),
            runnable
        ));
    }
    drive_backend(state);
}

fn record_queue_outcome(state: &AppState, engine: &str, code: i32, reason: &str, error: &str) {
    if let Ok(mut guard) = state.queue_last_result.lock() {
        *guard = Some(json!({
            "engine": engine,
            "code": code,
            "reason": reason,
            "error": error
        }));
    }
}

fn drive_backend(state: &AppState) {
    loop {
        if state.process.has_active_session() {
            return;
        }
        let mut last_seq = state.queue_driver_seq.load(Ordering::SeqCst);
        if let Some((seq, code, _elapsed, stopped)) = state.process.latest_outcome() {
            if seq != last_seq {
                if let Some((task_id, engine)) = state.queue.running_info() {
                    let reason = if stopped {
                        "stopped"
                    } else if code == 0 {
                        "success"
                    } else {
                        "failed"
                    };
                    let result = state.queue.finish(&task_id, code, reason);
                    let ok = result.get("ok").and_then(Value::as_bool) == Some(true);
                    crate::diagnostics::log(format!(
                        "queue:driver finish id={} engine={} code={} reason={} stopped={} ok={}",
                        task_id, engine, code, reason, stopped, ok
                    ));
                    if ok {
                        record_queue_outcome(state, &engine, code, reason, "");
                    }
                }
                last_seq = seq;
                state.queue_driver_seq.store(last_seq, Ordering::SeqCst);
            }
        }

        // Edge: frontend marked a task Running then got suspended before runCommand started it.
        if let Some((task_id, engine)) = state.queue.running_info() {
            if let Some(snapshot) = state.queue.running_snapshot() {
                if start_task(state, &task_id, &engine, &snapshot) {
                    return;
                }
                continue;
            }
            let result = state.queue.finish(&task_id, -1, "dispatch_failed");
            let finish_ok = result.get("ok").and_then(Value::as_bool) == Some(true);
            crate::diagnostics::log(format!(
                "queue:driver orphan_running id={} finish_ok={}",
                task_id, finish_ok
            ));
            if !finish_ok {
                // 落盘失败等永久错误：结束本轮驱动，避免 250ms 内紧循环刷日志。
                return;
            }
            record_queue_outcome(state, &engine, -1, "dispatch_failed", "任务快照缺失");
            continue;
        }

        let next = state.queue.next();
        let task = next.get("task").cloned().unwrap_or(Value::Null);
        if task.is_null() {
            state.close_guard.set_process_busy(false);
            return;
        }
        let task_id = task
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let engine = task
            .get("engine")
            .and_then(Value::as_str)
            .unwrap_or("video")
            .to_string();
        let snapshot = task.get("snapshot").cloned().unwrap_or(Value::Null);
        if start_task(state, &task_id, &engine, &snapshot) {
            return;
        }
    }
}

fn start_task(state: &AppState, task_id: &str, engine: &str, snapshot: &Value) -> bool {
    let result = crate::commands::app::run_cfg(state, snapshot);
    if result.get("ok").and_then(Value::as_bool) == Some(true) {
        crate::diagnostics::log(format!(
            "queue:driver dispatch id={} engine={}",
            task_id, engine
        ));
        return true;
    }
    let error = result
        .get("errors")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(Value::as_str)
        .unwrap_or("启动失败")
        .to_string();
    let transient = error.contains("正在收尾") || error.contains("任务正在启动");
    if transient {
        // 上一任务收尾/另一条派发路径正在启动：保留 Running 状态，下个轮询/通知再试。
        crate::diagnostics::log(format!(
            "queue:driver dispatch_wait id={} engine={} error={}",
            task_id, engine, error
        ));
        return true;
    }
    if error.contains("已有任务正在运行")
        && state.process.is_running()
        && state.queue.running_info().map(|(id, _)| id == task_id).unwrap_or(false)
    {
        // 前端与后端同时接管时另一侧已成功启动同一任务，不能误标为失败。
        crate::diagnostics::log(format!(
            "queue:driver dispatch_shared id={} engine={}",
            task_id, engine
        ));
        return true;
    }
    let finish = state.queue.finish(task_id, -1, "dispatch_failed");
    let finish_ok = finish.get("ok").and_then(Value::as_bool) == Some(true);
    crate::diagnostics::log(format!(
        "queue:driver dispatch_failed id={} engine={} error={} finish_ok={}",
        task_id, engine, error, finish_ok
    ));
    if !finish_ok {
        return true;
    }
    record_queue_outcome(state, engine, -1, "dispatch_failed", &error);
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takeover_waits_for_heartbeat_and_work() {
        assert!(!takeover_due(false, Duration::from_millis(500), true));
        assert!(!takeover_due(false, Duration::from_secs(5), false));
        assert!(takeover_due(false, TAKEOVER_AFTER, true));
        assert!(takeover_due(true, Duration::from_millis(10), false));
    }
}
