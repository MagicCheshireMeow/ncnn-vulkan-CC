

use super::model::{now_ts, QueueState, QueueStatus, QueueTask};


pub fn select_next(tasks: &[QueueTask]) -> Option<usize> {

    if tasks.iter().any(|task| task.status == QueueStatus::Running) {
        return None;
    }

    if let Some((index, _)) = tasks
        .iter()
        .enumerate()
        .find(|(_, task)| task.status == QueueStatus::Queued)
    {
        return Some(index);
    }

    let mut best: Option<(usize, f64)> = None;
    for (index, task) in tasks.iter().enumerate() {
        if task.status != QueueStatus::Paused {
            continue;
        }
        let at = task.paused_at.unwrap_or(0.0);
        match best {
            None => best = Some((index, at)),
            Some((_, current)) if at < current => best = Some((index, at)),
            _ => {}
        }
    }
    best.map(|(index, _)| index)
}


pub fn active_tail(tasks: &[QueueTask]) -> usize {
    tasks
        .iter()
        .rposition(|task| task.status.is_active())
        .map(|index| index + 1)
        .unwrap_or(0)
}


pub fn deferred_tail(tasks: &[QueueTask]) -> usize {
    tasks
        .iter()
        .rposition(|task| !task.status.is_terminal())
        .map(|index| index + 1)
        .unwrap_or(0)
}


pub fn apply_pause(task: &mut QueueTask) {
    task.status = QueueStatus::Paused;
    task.paused_at = Some(now_ts());
}


pub fn apply_resume(task: &mut QueueTask) {
    task.status = QueueStatus::Queued;
    task.paused_at = None;
}


pub fn apply_stop(task: &mut QueueTask) {
    task.status = QueueStatus::Stopped;
    task.paused_at = None;
}


pub fn apply_finish(task: &mut QueueTask, _code: i32, reason: &str) {
    if reason == "success" {
        task.status = QueueStatus::Succeeded;
        task.error = String::new();
    } else {
        task.status = QueueStatus::Failed;
        task.error = reason.to_string();
    }
    task.finish_reason = Some(reason.to_string());
    task.paused_at = None;
}


pub fn queued_indices(tasks: &[QueueTask]) -> Vec<usize> {
    tasks
        .iter()
        .enumerate()
        .filter(|(_, task)| task.status == QueueStatus::Queued)
        .map(|(index, _)| index)
        .collect()
}


pub fn move_within(state: &mut QueueState, id: &str, delta: i32) -> Result<(), String> {
    let indices = queued_indices(&state.tasks);
    let pos = indices
        .iter()
        .position(|&index| state.tasks[index].id == id)
        .ok_or_else(|| "任务不存在或当前状态不可排序（仅排队中可调整）".to_string())?;
    let target = (pos as i32 + delta).max(0).min(indices.len() as i32 - 1) as usize;
    if target != pos {
        let left = indices[pos];
        let right = indices[target];
        state.tasks.swap(left, right);
    }
    Ok(())
}


pub fn reorder_within(state: &mut QueueState, id: &str, to_index: usize) -> Result<(), String> {
    let indices = queued_indices(&state.tasks);
    let pos = indices
        .iter()
        .position(|&index| state.tasks[index].id == id)
        .ok_or_else(|| "任务不存在或当前状态不可排序（仅排队中可调整）".to_string())?;
    let target = to_index.min(indices.len().saturating_sub(1));
    if target != pos {
        let from = indices[pos];
        let to = indices[target];
        let task = state.tasks.remove(from);
        state.tasks.insert(to, task);
    }
    Ok(())
}
