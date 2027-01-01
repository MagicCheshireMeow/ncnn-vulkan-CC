

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{json, Value};
use uuid::Uuid;

use super::model::{now_ts, QueueState, QueueStatus, QueueTask};
use super::persistence;
use super::scheduler;


pub struct QueueManager {

    pub state: Arc<Mutex<QueueState>>,

    pub path: PathBuf,
}

impl QueueManager {

    pub fn new(path: PathBuf) -> Self {
        Self {
            state: Arc::new(Mutex::new(QueueState::default())),
            path,
        }
    }


    fn lock(&self) -> MutexGuard<'_, QueueState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }


    fn root(&self) -> &Path {
        self.path.parent().unwrap_or_else(|| Path::new("."))
    }


    fn persist_locked(&self, state: &QueueState) -> Result<(), String> {
        persistence::save_tasks(self.root(), &state.tasks)
    }


    fn error(message: impl Into<String>) -> Value {
        json!({"ok": false, "errors": [message.into()]})
    }


    fn change<F>(&self, change_fn: F) -> Value
    where
        F: FnOnce(&mut QueueState) -> Result<Value, String>,
    {
        let mut state = self.lock();
        let backup = state.tasks.clone();
        let result = match change_fn(&mut *state) {
            Ok(value) => value,
            Err(message) => {
                state.tasks = backup;
                return Self::error(message);
            }
        };
        if let Err(message) = self.persist_locked(&state) {
            // 持久化失败时回滚内存状态，避免 UI 显示成功但磁盘未落盘、重启丢失。
            state.tasks = backup;
            return Self::error(message);
        }
        result
    }


    pub fn restore(&self) {
        let loaded = persistence::load_tasks(self.root());
        let mut state = self.lock();
        match loaded {
            Err(message) => {
                crate::diagnostics::log(format!("queue:restore failed={} → empty", message));
                state.tasks.clear();
                state.interrupted_restored = 0;
            }
            Ok(tasks) => {
                let had_entries = !tasks.is_empty();
                let mut restored = Vec::with_capacity(tasks.len());
                let mut reset_count = 0usize;
                for mut task in tasks {
                    if task.status.is_terminal() {
                        continue;
                    }
                    if task.status == QueueStatus::Running {
                        task.status = QueueStatus::Queued;
                        task.paused_at = None;
                        reset_count += 1;
                    }
                    restored.push(task);
                }
                // 稳定整理为「活跃段 → 延后段」，兼容旧版可能出现的交错顺序。
                restored.sort_by_key(|task| if task.status.is_active() { 0u8 } else { 1u8 });
                state.tasks = restored;
                state.interrupted_restored = reset_count;
                crate::diagnostics::log(format!(
                    "queue:restore running_reset={} tasks={}",
                    reset_count,
                    state.tasks.len()
                ));


                if had_entries || !state.tasks.is_empty() {
                    if let Err(message) = self.persist_locked(&state) {
                        crate::diagnostics::log(format!("queue:restore persist_failed={}", message));
                    }
                }
            }
        }
    }


    pub fn persist_now(&self) {
        let state = self.lock();
        if let Err(message) = self.persist_locked(&state) {
            crate::diagnostics::log(format!("queue:exit persist_failed={}", message));
        }
    }


    pub fn enqueue(&self, cfg: Value) -> Value {
        if !cfg.is_object() {
            return Self::error("任务配置必须是对象");
        }
        let id = Uuid::new_v4().to_string();
        let created_at = now_ts();
        let task = QueueTask::from_cfg(&cfg, id, created_at);
        let task_id = task.id.clone();
        let engine = task.engine.clone();
        let dto_holder: std::cell::RefCell<Value> = std::cell::RefCell::new(Value::Null);
        self.change(|state| {
            let insert_at = scheduler::active_tail(&state.tasks);
            state.tasks.insert(insert_at, task);
            let position = state.tasks
                .iter()
                .take(insert_at + 1)
                .filter(|item| item.status == QueueStatus::Queued)
                .count();
            *dto_holder.borrow_mut() = state.tasks[insert_at].to_dto(insert_at + 1);
            crate::diagnostics::log(format!(
                "queue:enqueue id={} engine={} pos={}",
                task_id, engine, position
            ));
            Ok(json!({"ok": true, "id": task_id, "position": position, "task": dto_holder.borrow().clone()}))
        })
    }


    pub fn list(&self) -> Value {
        let mut state = self.lock();
        let tasks: Vec<Value> = state
            .tasks
            .iter()
            .enumerate()
            .map(|(index, task)| task.to_dto(index + 1))
            .collect();
        let running_id = state
            .tasks
            .iter()
            .find(|task| task.status == QueueStatus::Running)
            .map(|task| Value::String(task.id.clone()))
            .unwrap_or(Value::Null);
        let active_count = state
            .tasks
            .iter()
            .filter(|task| task.status.is_active())
            .count();
        let pending_count = state
            .tasks
            .iter()
            .filter(|task| task.status.is_deferred())
            .count();
        let resume_notice = state.interrupted_restored;
        state.interrupted_restored = 0;
        json!({
            "ok": true,
            "tasks": tasks,
            "runningId": running_id,
            "activeCount": active_count,
            "pendingCount": pending_count,
            "resumeNotice": resume_notice
        })
    }


    pub fn pause(&self, id: &str) -> Value {
        let task_id = id.to_string();
        self.change(move |state| {
            let index = state
                .find(&task_id)
                .ok_or_else(|| "任务不存在".to_string())?;
            if state.tasks[index].status != QueueStatus::Queued {
                return Err("仅排队中任务可暂停".to_string());
            }
            let from = state.tasks[index].status.as_str().to_string();
            scheduler::apply_pause(&mut state.tasks[index]);
            let mut task = state.tasks.remove(index);
            let insert_at = scheduler::deferred_tail(&state.tasks);
            state.tasks.insert(insert_at, task);
            task = state.tasks[insert_at].clone();
            crate::diagnostics::log(format!(
                "queue:state id={} from={} to={}",
                task_id, from, task.status.as_str()
            ));
            Ok(json!({"ok": true}))
        })
    }


    pub fn resume(&self, id: &str) -> Value {
        let task_id = id.to_string();
        self.change(move |state| {
            let index = state
                .find(&task_id)
                .ok_or_else(|| "任务不存在".to_string())?;
            if !state.tasks[index].status.is_deferred() {
                return Err("仅暂停或停止的任务可开始".to_string());
            }
            let from = state.tasks[index].status.as_str().to_string();
            scheduler::apply_resume(&mut state.tasks[index]);
            let mut task = state.tasks.remove(index);
            let insert_at = scheduler::active_tail(&state.tasks);
            state.tasks.insert(insert_at, task);
            task = state.tasks[insert_at].clone();
            crate::diagnostics::log(format!(
                "queue:state id={} from={} to={}",
                task_id, from, task.status.as_str()
            ));
            Ok(json!({"ok": true}))
        })
    }


    pub fn stop_task(&self, id: &str) -> Value {
        let task_id = id.to_string();
        self.change(move |state| {
            let index = state
                .find(&task_id)
                .ok_or_else(|| "任务不存在".to_string())?;
            if state.tasks[index].status != QueueStatus::Queued
                && state.tasks[index].status != QueueStatus::Paused
            {
                return Err("仅排队中或暂停任务可停止".to_string());
            }
            let from = state.tasks[index].status.as_str().to_string();
            scheduler::apply_stop(&mut state.tasks[index]);
            if from == "queued" {
                let task = state.tasks.remove(index);
                let insert_at = scheduler::deferred_tail(&state.tasks);
                state.tasks.insert(insert_at, task);
            }
            crate::diagnostics::log(format!(
                "queue:state id={} from={} to=stopped",
                task_id, from
            ));
            Ok(json!({"ok": true}))
        })
    }


    pub fn delete(&self, id: &str) -> Value {
        let task_id = id.to_string();
        self.change(move |state| {
            let index = state
                .find(&task_id)
                .ok_or_else(|| "任务不存在".to_string())?;
            if state.tasks[index].status == QueueStatus::Running {
                return Err("运行中任务只读，请使用主界面停止按钮".to_string());
            }
            state.tasks.remove(index);
            crate::diagnostics::log(format!("queue:state id={} to=deleted", task_id));
            Ok(json!({"ok": true}))
        })
    }


    pub fn move_task(&self, id: &str, delta: i32) -> Value {
        let task_id = id.to_string();
        self.change(move |state| {
            scheduler::move_within(state, &task_id, delta)?;
            Ok(json!({"ok": true}))
        })
    }


    pub fn reorder(&self, id: &str, to_index: usize) -> Value {
        let task_id = id.to_string();
        self.change(move |state| {
            scheduler::reorder_within(state, &task_id, to_index)?;
            Ok(json!({"ok": true}))
        })
    }


    pub fn running_info(&self) -> Option<(String, String)> {
        let state = self.lock();
        state
            .tasks
            .iter()
            .find(|task| task.status == QueueStatus::Running)
            .map(|task| (task.id.clone(), task.engine.clone()))
    }


    pub fn running_snapshot(&self) -> Option<Value> {
        let state = self.lock();
        state
            .tasks
            .iter()
            .find(|task| task.status == QueueStatus::Running)
            .map(|task| task.snapshot.clone())
    }


    pub fn has_runnable(&self) -> bool {
        let state = self.lock();
        state
            .tasks
            .iter()
            .any(|task| matches!(task.status, QueueStatus::Queued | QueueStatus::Paused))
    }


    pub fn next(&self) -> Value {
        let task_id_holder: std::cell::RefCell<Option<String>> = std::cell::RefCell::new(None);
        let result = self.change(|state| {
            let index = match scheduler::select_next(&state.tasks) {
                Some(index) => index,
                None => return Ok(json!({"ok": true, "task": Value::Null})),
            };
            let from = state.tasks[index].status.as_str().to_string();
            state.tasks[index].status = QueueStatus::Running;
            state.tasks[index].paused_at = None;
            let id = state.tasks[index].id.clone();
            let engine = state.tasks[index].engine.clone();
            *task_id_holder.borrow_mut() = Some(id.clone());
            crate::diagnostics::log(format!(
                "queue:state id={} from={} to=running",
                id, from
            ));
            crate::diagnostics::log(format!("queue:dispatch id={} engine={}", id, engine));
            Ok(json!({"ok": true, "task": state.tasks[index].to_dto(index + 1)}))
        });

        let _ = task_id_holder;
        result
    }


    pub fn finish(&self, id: &str, code: i32, reason: &str) -> Value {
        let task_id = id.to_string();
        let reason = if ["success", "failed", "stopped", "dispatch_failed"].contains(&reason) {
            reason.to_string()
        } else if code == 0 {
            "success".to_string()
        } else {
            "failed".to_string()
        };
        self.change(move |state| {
            let index = state
                .find(&task_id)
                .ok_or_else(|| "任务不存在".to_string())?;
            if state.tasks[index].status != QueueStatus::Running {
                return Err("仅运行中任务可结束".to_string());
            }
            let from = state.tasks[index].status.as_str().to_string();
            scheduler::apply_finish(&mut state.tasks[index], code, &reason);
            let to = state.tasks[index].status.as_str().to_string();
            // 终态只作历史展示：移到队列末尾，保证活跃段/延后段连续，
            // 否则 active_tail 会插到旧终态前、后续新任务可能插队到既有排队任务前面。
            let finished = state.tasks.remove(index);
            state.tasks.push(finished);
            prune_terminal_history(&mut state.tasks);
            crate::diagnostics::log(format!(
                "queue:state id={} from={} to={}",
                task_id, from, to
            ));
            Ok(json!({"ok": true}))
        })
    }


    pub fn clear_finished(&self) -> Value {
        self.change(|state| {
            let before = state.tasks.len();
            state.tasks.retain(|task| !task.status.is_terminal());
            let cleared = before - state.tasks.len();
            crate::diagnostics::log(format!("queue:clear_finished cleared={}", cleared));
            Ok(json!({"ok": true, "cleared": cleared}))
        })
    }
}

/// 与持久化层保持一致：内存中同样最多保留 50 条终态历史（按创建时间淘汰最旧）。
fn prune_terminal_history(tasks: &mut Vec<QueueTask>) {
    let terminal_count = tasks.iter().filter(|task| task.status.is_terminal()).count();
    if terminal_count <= persistence::MAX_TERMINAL_TASKS {
        return;
    }
    let to_drop = terminal_count - persistence::MAX_TERMINAL_TASKS;
    let mut terminal_indices: Vec<usize> = tasks
        .iter()
        .enumerate()
        .filter(|(_, task)| task.status.is_terminal())
        .map(|(index, _)| index)
        .collect();
    terminal_indices.sort_by(|a, b| {
        tasks[*a]
            .created_at
            .partial_cmp(&tasks[*b].created_at)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut drop_indices: Vec<usize> = terminal_indices.into_iter().take(to_drop).collect();
    drop_indices.sort_unstable_by(|a, b| b.cmp(a));
    for index in drop_indices {
        tasks.remove(index);
    }
}
