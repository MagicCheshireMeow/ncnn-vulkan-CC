

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{json, Value};
use uuid::Uuid;

use crate::events::EventSender;

/// 后端待取日志的硬上限（与前端 #logArea 的 2000 行 DOM 上限一致），
/// 避免隐藏到托盘/前端节流时 CLI 持续输出把内存无限堆高。
const MAX_PENDING_LOGS: usize = 2000;


#[derive(Debug, Clone, PartialEq)]
pub struct ProcessResult {

    pub code: i32,

    pub elapsed: f64,
}

impl ProcessResult {

    pub fn to_value(&self) -> Value {
        json!({"code": self.code, "elapsed": self.elapsed})
    }
}


#[derive(Debug, Clone, Default)]
struct PathProxy {

    temp_output: Option<PathBuf>,

    real_output: Option<PathBuf>,

    temp_refs: Vec<ProxyRef>,
}


#[derive(Debug, Clone)]
struct ProxyRef {

    temp: PathBuf,

    original: PathBuf,

    label: &'static str,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PathRole {

    Output,

    Image,

    Video,

    Audio,

    LastImage,

    Lora,
}

impl PathRole {

    fn of(flag: &str) -> Option<Self> {
        match flag {
            "-o" | "--output" => Some(Self::Output),
            "-i" | "--image" | "--reference" => Some(Self::Image),
            "--reference-video" => Some(Self::Video),
            "--reference-audio" => Some(Self::Audio),
            "--last-image" => Some(Self::LastImage),
            "--lora" => Some(Self::Lora),
            _ => None,
        }
    }


    fn label(self) -> &'static str {
        match self {
            Self::Output => "输出",
            Self::Image => "参考图",
            Self::Video => "参考视频",
            Self::Audio => "参考音频",
            Self::LastImage => "尾帧",
            Self::Lora => "LoRA",
        }
    }
}

impl PathProxy {

    fn tag() -> String {
        Uuid::new_v4().simple().to_string()[..8].to_string()
    }


    fn needs_proxy(text: &str) -> bool {
        text.chars().any(|c| !c.is_ascii())
    }


    fn resolve(cwd: &Path, value: &str) -> PathBuf {
        let path = Path::new(value);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            cwd.join(path)
        }
    }


    fn staging_dir(target: &Path) -> PathBuf {
        let mut current = target.parent().unwrap_or_else(|| Path::new(""));
        loop {
            let text = current.as_os_str().to_string_lossy();
            if !text.is_empty() && text.chars().all(|c| c.is_ascii()) {
                return current.to_path_buf();
            }
            match current.parent() {
                Some(parent) => current = parent,
                None => return std::env::temp_dir(),
            }
        }
    }


    fn is_ascii_path(path: &Path) -> bool {
        path.as_os_str().to_string_lossy().chars().all(|c| c.is_ascii())
    }


    fn probe_writable(dir: &Path) -> bool {
        if std::fs::create_dir_all(dir).is_err() {
            return false;
        }
        let probe = dir.join(format!("h3probe_{}", Self::tag()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)
        {
            Ok(_) => {
                let _ = std::fs::remove_file(&probe);
                true
            }
            Err(_) => false,
        }
    }


    fn writable_dir(dir: PathBuf) -> PathBuf {
        if Self::is_ascii_path(&dir) && Self::probe_writable(&dir) {
            return dir;
        }
        // 中文用户名下 %TEMP% 本身也含非 ASCII：逐级回退到纯 ASCII 且可写的目录。
        let mut candidates = vec![Self::staging_dir(&std::env::temp_dir())];
        if let Some(public) = std::env::var_os("PUBLIC") {
            candidates.push(PathBuf::from(public).join("h3-ncnn-vulkan-proxy"));
        }
        candidates.push(PathBuf::from(r"C:\Users\Public\h3-ncnn-vulkan-proxy"));
        if let Some(program_data) = std::env::var_os("ProgramData") {
            candidates.push(PathBuf::from(program_data).join("h3-ncnn-vulkan-proxy"));
        }
        for candidate in candidates {
            if Self::is_ascii_path(&candidate) && Self::probe_writable(&candidate) {
                return candidate;
            }
        }
        dir
    }


    fn unique_path(dir: &Path, prefix: &str, tag: &str, original: &Path, index: Option<usize>) -> PathBuf {
        let extension = original
            .extension()
            .map(|ext| format!(".{}", ext.to_string_lossy()))
            .unwrap_or_default();
        let base = match index {
            Some(index) => format!("{}_{}_{}{}", prefix, tag, index, extension),
            None => format!("{}_{}{}", prefix, tag, extension),
        };
        let candidate = dir.join(&base);
        if !candidate.exists() {
            return candidate;
        }

        for suffix in 1..=999u32 {
            let alternate = match index {
                Some(index) => format!("{}_{}_{}_{}{}", prefix, tag, index, suffix, extension),
                None => format!("{}_{}_{}{}", prefix, tag, suffix, extension),
            };
            let path = dir.join(alternate);
            if !path.exists() {
                return path;
            }
        }
        dir.join(format!("{}_{}_overflow{}", prefix, tag, extension))
    }


    fn apply(args: &[String], cwd: &Path) -> Result<(Vec<String>, Option<PathProxy>), String> {
        let mut rewritten = args.to_vec();
        let mut proxy = PathProxy::default();
        let tag = Self::tag();
        let mut ref_index = 0usize;
        let mut position = 1usize;


        let mut ref_dir: Option<PathBuf> = None;
        const VALUE_FLAGS: &[&str] = &[
            "-p", "--prompt", "-n", "--negative", "-s", "--size", "-f", "--frames",
            "-l", "--scheduler", "-r", "--seed", "-m", "--model", "-g", "--gpu",
            "-b", "--batch", "--lora-scale", "--reference-short-edge",
            "--reference-video-short-edge", "--kv-cache-mib", "--ram-budget",
            "--vram-budget", "--cache-dir", "--cache-size",
        ];

        while position < rewritten.len() {
            // 值本身可能恰好等于路径 flag（例如提示词就是 "-i"）：跳过已知非路径 flag 的值。
            if VALUE_FLAGS.contains(&rewritten[position].as_str()) {
                position += 2;
                continue;
            }
            let Some(role) = PathRole::of(&rewritten[position]) else {
                position += 1;
                continue;
            };
            if position + 1 >= rewritten.len() {
                position += 1;
                continue;
            }
            let original_value = rewritten[position + 1].clone();
            if !Self::needs_proxy(&original_value) {
                position += 2;
                continue;
            }

            if role == PathRole::Output {
                let real = Self::resolve(cwd, &original_value);
                let dir = Self::writable_dir(Self::staging_dir(&real));
                let temp = Self::unique_path(&dir, "h3tmp", &tag, &real, None);
                rewritten[position + 1] = temp.to_string_lossy().into_owned();
                proxy.real_output = Some(real);
                proxy.temp_output = Some(temp);
            } else {
                let original = Self::resolve(cwd, &original_value);
                if !original.is_file() {
                    let _ = proxy.cleanup();
                    return Err(format!(
                        "路径代理：{}文件不存在：{}",
                        role.label(),
                        original.display()
                    ));
                }
                let dir = ref_dir.get_or_insert_with(|| {
                    Self::writable_dir(Self::staging_dir(&std::env::temp_dir()))
                });
                let temp = Self::unique_path(dir, "h3ref", &tag, &original, Some(ref_index));
                if let Err(err) = std::fs::copy(&original, &temp) {
                    let _ = proxy.cleanup();
                    return Err(format!(
                        "路径代理：复制{}文件失败：{}（{}）",
                        role.label(),
                        original.display(),
                        err
                    ));
                }
                rewritten[position + 1] = temp.to_string_lossy().into_owned();
                proxy.temp_refs.push(ProxyRef {
                    temp,
                    original,
                    label: role.label(),
                });
                ref_index += 1;
            }
            position += 2;
        }

        let active = proxy.temp_output.is_some() || !proxy.temp_refs.is_empty();
        Ok((rewritten, active.then_some(proxy)))
    }


    fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(temp) = &self.temp_output {
            parts.push(format!("输出→{}", temp.display()));
        }

        for label in ["参考图", "参考视频", "参考音频", "尾帧", "LoRA"] {
            let count = self.temp_refs.iter().filter(|item| item.label == label).count();
            if count > 0 {
                parts.push(format!("{}×{}", label, count));
            }
        }
        parts.join("，")
    }


    fn move_into_place(temp: &Path, real: &Path) -> Result<Option<PathBuf>, String> {
        if let Some(parent) = real.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                std::fs::create_dir_all(parent)
                    .map_err(|err| format!("创建目标目录失败：{}（{}）", parent.display(), err))?;
            }
        }
        let backup = if real.exists() {
            let extension = real
                .extension()
                .map(|ext| format!(".{}", ext.to_string_lossy()))
                .unwrap_or_default();
            let path = real.with_file_name(format!("h3bak_{}{}", Self::tag(), extension));
            std::fs::rename(real, &path)
                .map_err(|err| format!("备份原文件失败：{}（{}）", path.display(), err))?;
            Some(path)
        } else {
            None
        };
        if let Err(rename_error) = std::fs::rename(temp, real) {

            match std::fs::copy(temp, real) {
                Ok(_) => {
                    let _ = std::fs::remove_file(temp);
                }
                Err(_) => {
                    // copy 可能已写出半截目标文件：先删掉残留，才能把原文件恢复回去。
                    let _ = std::fs::remove_file(real);
                    if let Some(path) = &backup {
                        let _ = std::fs::rename(path, real);
                    }
                    return Err(format!("搬运输出失败：{}", rename_error));
                }
            }
        }
        Ok(backup)
    }


    fn cleanup(&mut self) -> Vec<String> {
        let mut notes = Vec::new();
        if let Some(temp) = self.temp_output.take() {
            if temp.exists() {
                match std::fs::remove_file(&temp) {
                    Ok(_) => notes.push(format!("[路径代理] 已清理临时输出：{}", temp.display())),
                    Err(err) => notes.push(format!(
                        "[路径代理] 清理临时输出失败：{}（{}）",
                        temp.display(),
                        err
                    )),
                }
            }
        }
        for entry in self.temp_refs.drain(..) {
            if let Err(err) = std::fs::remove_file(&entry.temp) {

                notes.push(format!(
                    "[路径代理] 清理{}临时副本失败：{}（原文件：{}，{}）",
                    entry.label,
                    entry.temp.display(),
                    entry.original.display(),
                    err
                ));
            }
        }
        notes
    }


    fn finalize(&mut self, success: bool) -> Vec<String> {
        let mut notes = Vec::new();
        if success {
            if let (Some(temp), Some(real)) = (self.temp_output.take(), self.real_output.take()) {

                if !temp.exists() {
                    notes.extend(self.cleanup());
                    return notes;
                }
                match Self::move_into_place(&temp, &real) {
                    Ok(backup) => {
                        notes.push(format!("[路径代理] 已生成：{}", real.display()));
                        if let Some(path) = backup {
                            notes.push(format!("[路径代理] 原文件已备份：{}", path.display()));
                        }
                    }
                    Err(err) => {

                        notes.push(format!(
                            "[路径代理] {}；临时文件保留：{}",
                            err,
                            temp.display()
                        ));
                    }
                }
            }
        }
        notes.extend(self.cleanup());
        notes
    }
}


#[derive(Debug, Clone)]
struct ProcessOutcome {
    seq: u64,
    code: i32,
    elapsed: f64,
    stopped: bool,
}

impl ProcessOutcome {
    fn to_value(&self) -> Value {
        json!({"code": self.code, "elapsed": self.elapsed})
    }
}

#[derive(Debug, Default)]
struct ProcessState {

    child: Option<Child>,

    #[cfg(windows)]
    job: Option<OwnedHandle>,

    logs: VecDeque<(String, String)>,

    result: Option<ProcessResult>,

    pending_results: VecDeque<ProcessOutcome>,

    latest_outcome: Option<ProcessOutcome>,

    next_seq: u64,

    stop_requested: bool,

    start_time: Option<Instant>,

    path_proxy: Option<PathProxy>,

    exiting: bool,
}


#[derive(Debug, Clone)]
pub struct ProcessManager {

    state: Arc<Mutex<ProcessState>>,

    sender: Option<EventSender>,

    starting: Arc<AtomicBool>,
}

impl Default for ProcessManager {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(ProcessState::default())),
            sender: None,
            starting: Arc::new(AtomicBool::new(false)),
        }
    }
}

struct StartGuard<'a>(&'a AtomicBool);

impl Drop for StartGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[cfg(windows)]
fn attach_kill_on_close_job(child: &Child) -> Option<OwnedHandle> {
    use std::ffi::c_void;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return None;
        }
        let job = OwnedHandle::from_raw_handle(raw as _);
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = SetInformationJobObject(
            job.as_raw_handle() as _,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if set == 0 {
            return None;
        }
        let assigned = AssignProcessToJobObject(
            job.as_raw_handle() as _,
            child.as_raw_handle() as _,
        );
        if assigned == 0 {
            return None;
        }
        Some(job)
    }
}

fn push_log_locked(guard: &mut ProcessState, level: &str, text: String) {
    if guard.logs.len() >= MAX_PENDING_LOGS {
        guard.logs.pop_front();
    }
    guard.logs.push_back((level.to_string(), text));
}

impl ProcessManager {

    pub fn with_sender(sender: EventSender) -> Self {
        Self {
            state: Arc::new(Mutex::new(ProcessState::default())),
            sender: Some(sender),
            starting: Arc::new(AtomicBool::new(false)),
        }
    }


    fn push_log(state: &Arc<Mutex<ProcessState>>, level: &str, text: &str) {
        if let Ok(mut guard) = state.lock() {
            push_log_locked(&mut guard, level, text.to_string());
        }
    }


    pub fn run(
        &self,
        args: &[String],
        cwd: &Path,
        preview: &str,
        warnings: Vec<String>,
    ) -> Value {

        if self
            .starting
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return json!({"ok": false, "errors": ["任务正在启动，请稍后重试"]});
        }
        let _start_guard = StartGuard(&self.starting);

        match self.state.lock() {
            Ok(mut guard) => {
                if guard.exiting {
                    return json!({"ok": false, "errors": ["程序正在退出"]});
                }
                if let Some(child) = guard.child.as_mut() {
                    if child.try_wait().ok().flatten().is_none() {
                        return json!({"ok": false, "errors": ["已有任务正在运行，请先停止"]});
                    }
                    // child 已退出但后台收尾线程尚未发布结果：不能清槽后立刻开新进程，
                    // 否则旧收尾线程会 wait 到新进程并写错退出码/耗时。
                    return json!({"ok": false, "errors": ["上一任务正在收尾，请稍后重试"]});
                }
                #[cfg(windows)]
                {
                    guard.job = None;
                }
            }
            Err(_) => {
                return json!({"ok": false, "errors": ["启动进程失败：状态锁被污染"]});
            }
        }

        if args.is_empty() {
            return json!({"ok": false, "errors": ["启动进程失败：命令为空"]});
        }
        if !Path::new(&args[0]).is_file() {
            return json!({
                "ok": false,
                "errors": [format!("CLI 未找到：{}", args[0])],
            });
        }


        let (effective_args, proxy) = match PathProxy::apply(args, cwd) {
            Ok(value) => value,
            Err(err) => return json!({"ok": false, "errors": [err]}),
        };
        let proxy_note = proxy.as_ref().map(|item| item.describe());


        let mut command = crate::process::hidden_command(&args[0]);
        command
            .args(&effective_args[1..])
            .current_dir(cwd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(err) => {
                if let Some(mut active) = proxy {
                    let _ = active.cleanup();
                }
                return json!({"ok": false, "errors": [format!("启动进程失败：{}", err)]});
            }
        };
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();


        match self.state.lock() {
            Ok(mut guard) => {
                if guard.exiting {
                    // 启动期间退出流程已开始：立即终止刚拉起的进程并清理代理文件。
                    drop(guard);
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(mut active) = proxy {
                        let _ = active.cleanup();
                    }
                    return json!({"ok": false, "errors": ["程序正在退出"]});
                }
                #[cfg(windows)]
                {
                    // 进程退出时由系统关闭 Job 句柄，终止整个 CLI 进程树，避免 GUI 退出/崩溃后残留孤儿进程。
                    guard.job = attach_kill_on_close_job(&child);
                }
                guard.child = Some(child);
                guard.result = None;
                guard.stop_requested = false;
                guard.start_time = Some(Instant::now());
                guard.path_proxy = proxy;
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(mut active) = proxy {
                    let _ = active.cleanup();
                }
                return json!({"ok": false, "errors": ["启动进程失败：状态锁被污染"]});
            }
        }
        Self::push_log(&self.state, "i", &format!("$ {}", preview));
        if let Some(note) = proxy_note {
            Self::push_log(&self.state, "i", &format!("[路径代理] {}", note));
        }
        let pid = self
            .state
            .lock()
            .ok()
            .and_then(|guard| guard.child.as_ref().map(|child| child.id() as i64));
        self.emit_state("running", pid);

        let state = Arc::clone(&self.state);
        let sender = self.sender.clone();


        let out_state = Arc::clone(&state);
        let out_thread = std::thread::spawn(move || {
            read_stdout(stdout, &out_state);
        });

        let err_state = Arc::clone(&state);
        let err_thread = std::thread::spawn(move || {
            read_stderr(stderr, &err_state);
        });


        let join_state = Arc::clone(&state);
        let join_sender = sender;
        std::thread::spawn(move || {
            let _ = out_thread.join();
            let _ = err_thread.join();

            let (code, elapsed, stopped) = {
                let mut guard = join_state.lock().expect("进程状态锁被污染");
                if guard.exiting {
                    // 退出路径已主动清理临时文件并终止进程；不再回写结果，
                    // 让磁盘上的 Running 任务在下次启动按 PRD 重置为 Queued 自动恢复。
                    guard.child = None;
                    #[cfg(windows)]
                    {
                        guard.job = None;
                    }
                    return;
                }
                let code = guard
                    .child
                    .as_mut()
                    .and_then(|child| child.wait().ok())
                    .map(|status| status.code().unwrap_or(-1))
                    .unwrap_or(-1);
                let elapsed = guard
                    .start_time
                    .map(|start| start.elapsed().as_secs_f64())
                    .unwrap_or(0.0);
                let stopped = guard.stop_requested;
                guard.stop_requested = false;
                let rounded = round2(elapsed);
                let result = ProcessResult {
                    code,
                    elapsed: rounded,
                };
                guard.result = Some(result);
                guard.child = None;
                #[cfg(windows)]
                {
                    guard.job = None;
                }
                guard.next_seq += 1;
                let outcome = ProcessOutcome {
                    seq: guard.next_seq,
                    code,
                    elapsed: rounded,
                    stopped,
                };
                guard.pending_results.push_back(outcome.clone());
                guard.latest_outcome = Some(outcome);
                let status_line = format!(
                    "[完成] 退出码 {}，耗时 {:.1} 秒",
                    code, elapsed
                );
                push_log_locked(&mut guard, "s", status_line);
                if let Some(mut active) = guard.path_proxy.take() {
                    for note in active.finalize(code == 0 && !stopped) {
                        push_log_locked(&mut guard, "i", note);
                    }
                }
                (code, elapsed, stopped)
            };
            if let Some(sender) = join_sender {
                let _ = sender.put(
                    "process_state",
                    json!({
                        "status": "finished",
                        "code": code,
                        "elapsed": round2(elapsed),
                        "stopped": stopped
                    }),
                );
            }
            crate::queue::driver::notify();
        });

        json!({"ok": true, "command": preview.to_string(), "warnings": warnings})
    }


    pub fn stop(&self) -> Value {
        let (pid, killed) = {
            let mut guard = match self.state.lock() {
                Ok(guard) => guard,
                Err(_) => return json!({"ok": false, "errors": ["停止失败：状态锁被污染"]}),
            };
            let is_running = guard
                .child
                .as_mut()
                .is_some_and(|child| child.try_wait().ok().flatten().is_none());
            if !is_running {
                return json!({"ok": false, "errors": ["当前没有正在运行的任务"]});
            }
            let pid = guard.child.as_ref().map(|child| child.id()).unwrap_or(0);
            guard.stop_requested = true;
            #[cfg(windows)]
            {

                let tree = crate::process::hidden_command("taskkill")
                    .args(["/PID", &pid.to_string(), "/T", "/F"])
                    .output()
                    .map(|out| out.status.success())
                    .unwrap_or(false);
                if !tree {
                    if let Some(child) = guard.child.as_mut() {
                        let _ = child.kill();
                    }
                }
                (pid as i64, true)
            }
            #[cfg(not(windows))]
            {
                if let Some(child) = guard.child.as_mut() {
                    let _ = child.kill();
                }
                (pid as i64, true)
            }
        };

        let cleanup_notes = match self.state.lock() {
            Ok(mut guard) => guard
                .path_proxy
                .take()
                .map(|mut active| active.cleanup())
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        for note in cleanup_notes {
            Self::push_log(&self.state, "i", &note);
        }
        self.emit_state("stopped", Some(pid));
        let _ = killed;
        json!({"ok": true})
    }


    pub fn poll_logs(&self) -> Value {
        let mut guard = match self.state.lock() {
            Ok(guard) => guard,
            Err(_) => return json!({"ok": false, "lines": [], "running": false, "result": null, "results": []}),
        };
        let mut outcomes: Vec<ProcessOutcome> = guard.pending_results.drain(..).collect();
        let legacy = guard.result.take();
        if outcomes.is_empty() {
            if let Some(item) = &legacy {
                if let Some(mut active) = guard.path_proxy.take() {
                    for note in active.finalize(item.code == 0) {
                        push_log_locked(&mut guard, "i", note);
                    }
                }
                outcomes.push(ProcessOutcome {
                    seq: guard.next_seq,
                    code: item.code,
                    elapsed: item.elapsed,
                    stopped: false,
                });
            }
        }
        let results: Vec<Value> = outcomes.iter().map(ProcessOutcome::to_value).collect();
        let result = results.last().cloned().unwrap_or(Value::Null);
        let mut lines: Vec<Value> = Vec::new();
        while let Some((level, text)) = guard.logs.pop_front() {
            lines.push(json!([level, text]));
        }
        let running = guard
            .child
            .as_mut()
            .is_some_and(|child| child.try_wait().ok().flatten().is_none());


        json!({"ok": true, "lines": lines, "running": running, "result": result, "results": results})
    }


    pub fn latest_outcome(&self) -> Option<(u64, i32, f64, bool)> {
        self.state.lock().ok().and_then(|guard| {
            guard
                .latest_outcome
                .as_ref()
                .map(|item| (item.seq, item.code, item.elapsed, item.stopped))
        })
    }


    pub fn is_running(&self) -> bool {
        self.state
            .lock()
            .ok()
            .and_then(|mut guard| {
                guard
                    .child
                    .as_mut()
                    .and_then(|child| child.try_wait().ok().flatten().is_none().then_some(true))
            })
            .unwrap_or(false)
    }

    /// child 槽仍被占用（含进程已退出但收尾线程尚未发布结果的短暂窗口）。
    pub fn has_active_session(&self) -> bool {
        self.state
            .lock()
            .ok()
            .and_then(|guard| guard.child.as_ref().map(|_| true))
            .unwrap_or(false)
    }

    pub fn is_exiting(&self) -> bool {
        self.state.lock().ok().and_then(|guard| Some(guard.exiting)).unwrap_or(false)
    }

    /// 退出程序前的同步清理：终止 CLI 进程树、释放 Job 句柄、立即清理 PathProxy 临时文件，
    /// 同时标记 exiting 阻止队列驱动在退出过程中重新拉起下一个任务。
    pub fn shutdown_for_exit(&self) -> bool {
        let mut killed = false;
        let cleanup_notes = match self.state.lock() {
            Ok(mut guard) => {
                guard.exiting = true;
                guard.stop_requested = true;
                if let Some(child) = guard.child.as_mut() {
                    if child.try_wait().ok().flatten().is_none() {
                        killed = true;
                        #[cfg(windows)]
                        {
                            let pid = child.id();
                            let tree = crate::process::hidden_command("taskkill")
                                .args(["/PID", &pid.to_string(), "/T", "/F"])
                                .output()
                                .map(|out| out.status.success())
                                .unwrap_or(false);
                            if !tree {
                                let _ = child.kill();
                            }
                        }
                        #[cfg(not(windows))]
                        {
                            let _ = child.kill();
                        }
                    }
                }
                #[cfg(windows)]
                {
                    guard.job = None;
                }
                guard
                    .path_proxy
                    .take()
                    .map(|mut active| active.cleanup())
                    .unwrap_or_default()
            }
            Err(_) => Vec::new(),
        };
        let _ = cleanup_notes;
        killed
    }


    pub fn show_help(exe: &Path, cwd: &Path) -> Value {
        if !exe.is_file() {
            return json!({"ok": false, "text": format!("找不到 CLI 可执行文件：{}", exe.display())});
        }

        match crate::process::hidden_command(exe)
            .arg("-h")
            .current_dir(cwd)
            .output()
        {
            Ok(output) => {
                let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
                text.push_str(&String::from_utf8_lossy(&output.stderr));
                let trimmed = text.trim();
                json!({"ok": true, "text": if trimmed.is_empty() { "(帮助信息为空)" } else { trimmed }})
            }
            Err(err) => json!({"ok": false, "text": format!("读取帮助失败：{}", err)}),
        }
    }


    fn emit_state(&self, status: &str, pid: Option<i64>) {
        if let Some(sender) = &self.sender {
            let _ = sender.put(
                "process_state",
                json!({"status": status, "pid": pid}),
            );
        }
    }


    #[cfg(test)]
    pub fn inject_log(&self, level: &str, text: &str) {
        Self::push_log(&self.state, level, text);
    }
}


fn read_lines<R: BufRead, S: Into<String>>(
    reader: Option<R>,
    level: S,
    state: &Arc<Mutex<ProcessState>>,
) {
    let level = level.into();
    let Some(mut reader) = reader else { return; };


    let mut buffer: Vec<u8> = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) => break,
            Ok(_) => {

                let text = String::from_utf8_lossy(&buffer)
                    .trim_end_matches(['\r', '\n'])
                    .to_string();
                if let Ok(mut guard) = state.lock() {
                    push_log_locked(&mut guard, &level, text);
                }
            }
            Err(err) => {
                let text = format!("[日志读取异常] {}", err);
                if let Ok(mut guard) = state.lock() {
                    push_log_locked(&mut guard, "e", text);
                }
                break;
            }
        }
    }
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}


fn read_stdout(stream: Option<std::process::ChildStdout>, state: &Arc<Mutex<ProcessState>>) {
    read_lines(stream.map(BufReader::new), "o", state);
}

fn read_stderr(stream: Option<std::process::ChildStderr>, state: &Arc<Mutex<ProcessState>>) {
    read_lines(stream.map(BufReader::new), "e", state);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_script() -> String {

        #[cfg(windows)]
        {
            let path = std::env::temp_dir().join(format!("h3_fake_cli_{}.bat", std::process::id()));
            let body = "@echo off\r\necho line-one\r\necho line-two\r\necho err-line 1>&2\r\n";
            std::fs::write(&path, body).unwrap();
            path.to_string_lossy().into_owned()
        }
        #[cfg(not(windows))]
        {
            let path = std::env::temp_dir().join(format!("h3_fake_cli_{}.sh", std::process::id()));
            let body = "#!/bin/sh\necho line-one\necho line-two\necho err-line >&2\n";
            std::fs::write(&path, body).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            path.to_string_lossy().into_owned()
        }
    }

    #[test]
    fn run_poll_logs_captures_both_streams_and_result() {
        let exe = test_script();
        let manager = ProcessManager::default();
        let args = vec![exe.clone()];
        let cwd = std::env::temp_dir();
        let started = manager.run(&args, &cwd, "fake-cli", vec![]);
        assert_eq!(started["ok"], true, "启动应成功: {:?}", started);
        assert_eq!(started["command"], "fake-cli");
        assert_eq!(started["warnings"], json!([]));


        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if !manager.is_running()
                && manager
                    .state
                    .lock()
                    .unwrap()
                    .result
                    .is_some()
            {
                break;
            }
            if Instant::now() > deadline {
                panic!("假 CLI 未在 5 秒内完成");
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        let poll = manager.poll_logs();
        let lines = poll["lines"].as_array().unwrap();

        assert!(lines.iter().any(|l| l[0] == "i" && l[1] == "$ fake-cli"), "preview 日志");
        assert!(lines.iter().any(|l| l[0] == "o" && l[1] == "line-one"), "stdout 逐行");
        assert!(lines.iter().any(|l| l[0] == "o" && l[1] == "line-two"), "stdout 逐行");


        assert!(lines.iter().any(|l| l[0] == "e" && l[1].as_str().unwrap().starts_with("err-line")), "stderr 逐行");
        assert!(lines.iter().any(|l| l[0] == "s" && l[1].as_str().unwrap().contains("退出码")), "status 行");
        assert_eq!(poll["running"], false);
        assert_eq!(poll["result"]["code"], 0, "退出码 0");
        assert!(poll["result"]["elapsed"].as_f64().unwrap() >= 0.0);


        let poll2 = manager.poll_logs();
        assert_eq!(poll2["lines"], json!([]));
        assert_eq!(poll2["result"], Value::Null);
    }

    #[test]
    fn stop_terminates_running_process() {

        #[cfg(windows)]
        let exe = {
            let path = std::env::temp_dir().join(format!("h3_long_cli_{}.bat", std::process::id()));
            std::fs::write(&path, "@echo off\r\nping -n 20 127.0.0.1 >nul\r\n").unwrap();
            path.to_string_lossy().into_owned()
        };
        #[cfg(not(windows))]
        let exe = {
            let path = std::env::temp_dir().join(format!("h3_long_cli_{}.sh", std::process::id()));
            std::fs::write(&path, "#!/bin/sh\nsleep 20\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            path.to_string_lossy().into_owned()
        };

        let manager = ProcessManager::default();
        let started = manager.run(&[exe.clone()], &std::env::temp_dir(), "$ long", vec![]);
        assert_eq!(started["ok"], true);
        assert!(manager.is_running(), "进程应处于运行态");


        let second = manager.run(&[exe], &std::env::temp_dir(), "$ second", vec![]);
        assert_eq!(second["ok"], false);
        assert_eq!(second["errors"][0], "已有任务正在运行，请先停止");

        let stopped = manager.stop();
        assert_eq!(stopped["ok"], true, "停止应成功: {:?}", stopped);


        let deadline = Instant::now() + std::time::Duration::from_secs(3);
        while manager.is_running() && Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let stopped2 = manager.stop();
        assert_eq!(stopped2["ok"], false);
        assert_eq!(stopped2["errors"][0], "当前没有正在运行的任务");
    }

    #[test]
    fn stop_when_idle_reports_error() {
        let manager = ProcessManager::default();
        let stopped = manager.stop();
        assert_eq!(stopped, json!({"ok": false, "errors": ["当前没有正在运行的任务"]}));
    }

    #[test]
    fn run_missing_exe_reports_error() {
        let manager = ProcessManager::default();
        let started = manager.run(
            &["C:\\__no_such_cli__.exe".to_string()],
            &std::env::temp_dir(),
            "$ none",
            vec![],
        );
        assert_eq!(started["ok"], false);
        assert!(started["errors"][0].as_str().unwrap().contains("CLI 未找到"));
    }

    #[test]
    fn pending_logs_capped_to_latest_lines() {
        let manager = ProcessManager::default();
        for i in 0..(MAX_PENDING_LOGS + 123) {
            manager.inject_log("o", &format!("line-{}", i));
        }
        let poll = manager.poll_logs();
        let lines = poll["lines"].as_array().unwrap();
        assert_eq!(lines.len(), MAX_PENDING_LOGS, "后端待取日志必须有上限");
        assert_eq!(lines[0][1], json!("line-123"), "淘汰最旧日志、保留最新日志");
        assert_eq!(lines[MAX_PENDING_LOGS - 1][1], json!(format!("line-{}", MAX_PENDING_LOGS + 122)));
    }

    #[cfg(windows)]
    #[test]
    fn job_object_kills_child_when_handle_closed() {
        let mut cmd = crate::process::hidden_command("cmd");
        cmd.args(["/C", "ping", "-n", "20", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = cmd.spawn().expect("spawn ping");
        let job = attach_kill_on_close_job(&child).expect("attach job object");
        drop(job);
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if child.try_wait().unwrap().is_some() {
                break;
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                panic!("Job Object 关闭后子进程仍存活");
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn inject_log_queue_semantics() {
        let manager = ProcessManager::default();
        manager.inject_log("o", "alpha");
        manager.inject_log("e", "beta");
        let poll = manager.poll_logs();
        assert_eq!(poll["lines"], json!([["o", "alpha"], ["e", "beta"]]));
        assert_eq!(poll["running"], false);
        assert_eq!(poll["result"], Value::Null);
    }

    #[test]
    fn process_result_shape() {
        assert_eq!(
            ProcessResult { code: 7, elapsed: 1.23 }.to_value(),
            json!({"code": 7, "elapsed": 1.23})
        );
        assert_eq!(round2(1.23456), 1.23);
    }


    #[test]
    fn path_proxy_ascii_paths_are_complete_noop() {
        let cwd = std::env::temp_dir();
        let args = vec![
            "fake.exe".to_string(),
            "-t".into(),
            "t2va".into(),
            "-o".into(),
            cwd.join("ascii-out.mkv").to_string_lossy().into_owned(),
            "-f".into(),
            "22".into(),
        ];
        let (rewritten, proxy) = PathProxy::apply(&args, &cwd).unwrap();
        assert_eq!(rewritten, args, "ASCII 路径 argv 必须逐字不变");
        assert!(proxy.is_none(), "ASCII 路径不得触发代理");
        assert!(!PathProxy::needs_proxy("C:/Users/i/Desktop/out.mkv"));
        assert!(PathProxy::needs_proxy("D:/镖人/out.mkv"));
    }

    #[test]
    fn path_proxy_chinese_output_rewrites_argv_and_preserves_caller_snapshot() {
        let cwd = std::env::temp_dir();
        let real = cwd.join(format!("镖人_{}", std::process::id())).join("s1-1.mkv");
        let args = vec![
            "fake.exe".to_string(),
            "-t".into(),
            "t2va".into(),
            "-o".into(),
            real.to_string_lossy().into_owned(),
            "-f".into(),
            "22".into(),
        ];
        let snapshot = serde_json::to_string(&args).unwrap();
        let (rewritten, proxy) = PathProxy::apply(&args, &cwd).unwrap();
        assert_eq!(serde_json::to_string(&args).unwrap(), snapshot, "队列快照不可被代理改写");

        let proxy = proxy.expect("中文 -o 应触发代理");
        let temp = proxy.temp_output.clone().unwrap();
        assert_eq!(proxy.real_output.as_ref().unwrap(), &real);
        assert!(temp.to_string_lossy().chars().all(|c| c.is_ascii()), "临时输出必须纯 ASCII");
        assert_eq!(temp.extension().unwrap(), "mkv", "扩展名必须保留以供 CLI 选编码器");
        assert_eq!(temp.parent().unwrap(), cwd.as_path(), "中文目录应上溯到最近的 ASCII 祖先（同卷）");
        assert_eq!(rewritten[4], temp.to_string_lossy().into_owned());
        assert_eq!(rewritten[0], args[0], "exe 路径不得被改写");
        assert!(!PathProxy::apply(&args, &cwd).unwrap().1.unwrap().describe().is_empty());
    }

    #[test]
    fn path_proxy_chinese_reference_is_copied_then_cleaned() {
        let original = std::env::temp_dir().join(format!("h3_原图_{}.png", std::process::id()));
        std::fs::write(&original, b"\x89PNG\r\nproxy-test").unwrap();
        let args = vec![
            "fake.exe".to_string(),
            "-i".into(),
            original.to_string_lossy().into_owned(),
        ];
        let (rewritten, proxy) = PathProxy::apply(&args, &std::env::temp_dir()).unwrap();
        let mut proxy = proxy.expect("中文 -i 应触发代理");
        let temp = proxy.temp_refs[0].temp.clone();
        let source = proxy.temp_refs[0].original.clone();
        assert_eq!(proxy.temp_refs[0].label, "参考图");
        assert_eq!(source, original);
        assert!(temp.to_string_lossy().chars().all(|c| c.is_ascii()));
        assert_eq!(std::fs::read(&temp).unwrap(), std::fs::read(&original).unwrap());
        assert_eq!(rewritten[2], temp.to_string_lossy().into_owned());

        proxy.cleanup();
        assert!(!temp.exists(), "临时参考图副本必须被清理");
        assert!(original.exists(), "原始参考图不得被删除");
        std::fs::remove_file(&original).unwrap();
    }

    fn seed_proxy_manager(code: i32, with_real: bool, case: &str) -> (ProcessManager, PathBuf, PathBuf, PathBuf) {
        let manager = ProcessManager::default();
        let suffix = format!("{}_{}_{}", std::process::id(), code, case);
        let temp = std::env::temp_dir().join(format!("h3tmp_seed_{}.mkv", suffix));
        let real = std::env::temp_dir().join(format!("h3_成片_{}.mkv", suffix));
        let reference = std::env::temp_dir().join(format!("h3ref_seed_{}.png", suffix));
        std::fs::write(&temp, b"new-video").unwrap();
        std::fs::write(&reference, b"ref-copy").unwrap();
        if with_real {
            std::fs::write(&real, b"old-video").unwrap();
        } else {
            let _ = std::fs::remove_file(&real);
        }
        {
            let mut guard = manager.state.lock().unwrap();
            guard.result = Some(ProcessResult { code, elapsed: 1.25 });
            guard.path_proxy = Some(PathProxy {
                temp_output: Some(temp.clone()),
                real_output: Some(real.clone()),
                temp_refs: vec![ProxyRef {
                    temp: reference.clone(),
                    original: PathBuf::from("D:\\镖人\\pic.png"),
                    label: "参考图",
                }],
            });
        }
        (manager, temp, real, reference)
    }

    #[test]
    fn path_proxy_finalize_success_moves_output_and_cleans_refs() {
        let (manager, temp, real, reference) = seed_proxy_manager(0, false, "success");
        let poll = manager.poll_logs();
        assert_eq!(poll["result"]["code"], 0, "result 语义不变");
        assert_eq!(std::fs::read(&real).unwrap(), b"new-video", "成功时文件必须落在真实中文路径");
        assert!(!temp.exists(), "临时输出必须被搬走");
        assert!(!reference.exists(), "临时参考图必须被清理");
        assert!(poll["lines"].as_array().unwrap().iter().any(|line| {
            line[0] == "i" && line[1].as_str().unwrap().contains("已生成")
        }), "搬运结果应有可取证日志");
        let _ = std::fs::remove_file(&real);
    }

    #[test]
    fn path_proxy_finalize_nonzero_code_cleans_everything() {
        let (manager, temp, real, reference) = seed_proxy_manager(3, false, "failure");
        let poll = manager.poll_logs();
        assert_eq!(poll["result"]["code"], 3, "非 0 退出码原样返回");
        assert!(!temp.exists(), "失败时临时输出必须清理");
        assert!(!reference.exists(), "失败时临时参考图必须清理");
        assert!(!real.exists(), "失败时不得产出目标文件");
    }

    #[test]
    fn path_proxy_finalize_existing_output_is_backed_up() {
        let (manager, temp, real, reference) = seed_proxy_manager(0, true, "backup");
        let _ = manager.poll_logs();
        assert_eq!(std::fs::read(&real).unwrap(), b"new-video");
        let backups: Vec<PathBuf> = std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .filter_map(|entry| entry.ok().map(|item| item.path()))
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("h3bak_"))
            })
            .filter(|path| std::fs::read(path).ok().as_deref() == Some(b"old-video".as_slice()))
            .collect();
        assert!(!backups.is_empty(), "已存在的成片必须先备份再覆盖");
        for path in backups {
            let _ = std::fs::remove_file(path);
        }
        assert!(!temp.exists() && !reference.exists());
        let _ = std::fs::remove_file(&real);
    }

    #[test]
    fn path_proxy_stop_cleans_temp_files() {
        #[cfg(windows)]
        let exe = {
            let path = std::env::temp_dir().join(format!("h3_proxy_long_{}.bat", std::process::id()));
            std::fs::write(&path, "@echo off\r\nping -n 20 127.0.0.1 >nul\r\n").unwrap();
            path.to_string_lossy().into_owned()
        };
        #[cfg(not(windows))]
        let exe = {
            let path = std::env::temp_dir().join(format!("h3_proxy_long_{}.sh", std::process::id()));
            std::fs::write(&path, "#!/bin/sh\nsleep 20\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            path.to_string_lossy().into_owned()
        };
        let manager = ProcessManager::default();
        let cwd = std::env::temp_dir();
        assert_eq!(manager.run(&[exe], &cwd, "$ long-proxy", vec![])["ok"], true);
        assert!(manager.is_running(), "长驻假 CLI 应处于运行态");
        let temp = cwd.join(format!("h3tmp_stop_{}.mkv", std::process::id()));
        std::fs::write(&temp, b"partial").unwrap();
        {
            let mut guard = manager.state.lock().unwrap();
            guard.path_proxy = Some(PathProxy {
                temp_output: Some(temp.clone()),
                real_output: Some(cwd.join("镖人-stop.mkv")),
                temp_refs: Vec::new(),
            });
        }
        assert_eq!(manager.stop()["ok"], true);
        assert!(!temp.exists(), "stop() 必须立即清理临时输出");
        assert!(manager.state.lock().unwrap().path_proxy.is_none());
    }


    #[test]
    #[ignore = "需要真实 CLI / GPU / 模型，手动 --ignored 执行"]
    fn real_machine_path_proxy_chinese_output() {
        let app_root = PathBuf::from(r"C:\ProtableApp\ncnn vulkan CC");
        let exe = app_root
            .join("h3-ncnn-vulkan-20261210-windows")
            .join("h3-ncnn-vulkan.exe");
        if !exe.is_file() {
            eprintln!("[真机] CLI 不存在，跳过：{}", exe.display());
            return;
        }
        let exe_text = exe.to_string_lossy().into_owned();
        let cn_dir = std::env::temp_dir().join("镖人_路径代理验证");
        let _ = std::fs::create_dir_all(&cn_dir);
        let out = cn_dir.join(format!("成片_{}.mkv", std::process::id()));
        let out_text = out.to_string_lossy().into_owned();
        let _ = std::fs::remove_file(&out);

        let wait = |manager: &ProcessManager| {
            let deadline = Instant::now() + std::time::Duration::from_secs(900);
            loop {
                let done = !manager.is_running()
                    && manager.state.lock().unwrap().result.is_some();
                if done {
                    break;
                }
                if Instant::now() > deadline {
                    panic!("真机 CLI 900 秒未完成");
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        };


        let cfg = json!({
            "prompts": ["a red ceramic teapot rotates on a table"],
            "output": out_text.clone(),
            "mode": "t2va", "size": "256,256", "sizeExplicit": true,
            "frames": 22, "scheduler": 50, "seed": 42,
            "roughMode": 0, "kvCacheMib": 6144, "ramBudget": 0, "vramBudget": 0,
            "modelDir": "models/h3",
        });
        let built = crate::commands::build::build_video_command(&cfg, &exe_text);
        assert!(built.errors.is_empty(), "cfg 应合法: {:?}", built.errors);
        assert!(built.args.iter().any(|item| item.contains("镖人")), "队列快照保留中文路径");
        let manager = ProcessManager::default();
        let started = manager.run(&built.args, &app_root, &built.preview, vec![]);
        assert_eq!(started["ok"], true, "启动应成功: {:?}", started);
        wait(&manager);
        let poll = manager.poll_logs();
        assert_eq!(poll["result"]["code"], 0, "真机 rc 必须为 0: {:?}", poll["result"]);
        assert!(
            out.is_file() && std::fs::metadata(&out).unwrap().len() > 0,
            "真实中文路径应生成非空成片：{}",
            out.display()
        );
        let logs = poll["lines"].as_array().unwrap();
        assert!(logs.iter().any(|line| line[1].as_str().unwrap().contains("h3tmp_")), "应看到代理临时路径");
        assert!(logs.iter().any(|line| line[1].as_str().unwrap().contains("已生成")), "应看到搬运回真实路径的日志");
        let _ = std::fs::remove_file(&out);
    }


    #[test]
    #[ignore = "需要真实 CLI / GPU / 模型，手动 --ignored 执行"]
    fn real_machine_path_proxy_chinese_reference() {
        let app_root = PathBuf::from(r"C:\ProtableApp\ncnn vulkan CC");
        let exe = app_root
            .join("h3-ncnn-vulkan-20261210-windows")
            .join("h3-ncnn-vulkan.exe");
        if !exe.is_file() {
            eprintln!("[真机] CLI 不存在，跳过：{}", exe.display());
            return;
        }
        let exe_text = exe.to_string_lossy().into_owned();
        let cn_dir = std::env::temp_dir().join("镖人_路径代理验证");
        let _ = std::fs::create_dir_all(&cn_dir);
        let reference = cn_dir.join(format!("参考_{}.png", std::process::id()));
        let sample = PathBuf::from(r"C:\Users\i\work\gpu_test_window.png");
        if !sample.is_file() {
            eprintln!("[真机] 样例图片不存在，跳过：{}", sample.display());
            return;
        }
        std::fs::copy(&sample, &reference).unwrap();
        let ref_text = reference.to_string_lossy().into_owned();
        let out_text = cn_dir.join(format!("估算_{}.mkv", std::process::id())).to_string_lossy().into_owned();

        let cfg = json!({
            "prompts": ["a cat"], "output": out_text,
            "mode": "ref2va", "refImages": [ref_text.clone()],
            "referenceShortEdge": 512,
            "size": "256,256", "sizeExplicit": true, "frames": 22,
            "scheduler": 50, "seed": 42, "modelDir": "models/h3",
            "estimateMemory": true,
        });
        let built = crate::commands::build::build_video_command(&cfg, &exe_text);
        assert!(built.errors.is_empty(), "cfg 应合法: {:?}", built.errors);
        assert!(built.args.iter().any(|item| item.contains("镖人")), "队列快照保留中文参考图路径");
        let manager = ProcessManager::default();
        assert_eq!(manager.run(&built.args, &app_root, &built.preview, vec![])["ok"], true);
        let deadline = Instant::now() + std::time::Duration::from_secs(180);
        loop {
            if !manager.is_running() && manager.state.lock().unwrap().result.is_some() {
                break;
            }
            if Instant::now() > deadline {
                panic!("真机参考图 CLI 180 秒未完成");
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        let poll = manager.poll_logs();
        assert_eq!(poll["result"]["code"], 0, "中文参考图不应再 0xC0000409: {:?}", poll["result"]);
        assert!(poll["lines"].as_array().unwrap().iter().any(|line| {
            line[1].as_str().unwrap().contains("参考图×1")
        }), "应记录参考图代理");
        assert!(reference.is_file(), "原始参考图不得被删除");
        let _ = std::fs::remove_file(&reference);
    }

    #[test]
    fn path_proxy_queue_snapshot_stays_original_after_apply() {

        let cfg = json!({
            "engine": "video", "prompt": "镖人",
            "output": "D:/镖人/s1-1.mkv", "mode": "t2va",
        });
        let before = cfg.to_string();
        let args = vec![
            "fake.exe".to_string(),
            "-o".into(),
            cfg["output"].as_str().unwrap().to_string(),
        ];
        let (rewritten, proxy) = PathProxy::apply(&args, &std::env::temp_dir()).unwrap();
        assert_eq!(cfg.to_string(), before, "队列快照（cfg）不得被改写");
        assert_ne!(rewritten[2], cfg["output"].as_str().unwrap());
        let mut proxy = proxy.unwrap();
        let temp = proxy.temp_output.take().unwrap();
        assert!(temp.to_string_lossy().chars().all(|c| c.is_ascii()));
    }


    #[test]
    fn path_proxy_covers_every_cli_file_path_flag() {
        let cwd = std::env::temp_dir();
        let source = cwd.join(format!("h3_全参数样本_{}.wav", std::process::id()));
        std::fs::write(&source, b"RIFFfake-wav").unwrap();
        let source_text = source.to_string_lossy().into_owned();

        let file_flags = [
            "-i", "--image", "--reference", "--reference-video", "--reference-audio",
            "--last-image", "--lora",
        ];
        for flag in file_flags {
            let args = vec!["fake.exe".to_string(), flag.to_string(), source_text.clone()];
            let (rewritten, proxy) = PathProxy::apply(&args, &cwd).unwrap();
            let proxy = proxy.unwrap_or_else(|| panic!("{} 应触发代理", flag));
            assert_eq!(proxy.temp_refs.len(), 1, "{} 应只代理一个文件", flag);
            assert!(PathRole::of(flag).is_some(), "{} 必须在角色表内", flag);
            let temp = proxy.temp_refs[0].temp.clone();
            assert!(temp.to_string_lossy().chars().all(|c| c.is_ascii()));
            assert_eq!(rewritten[2], temp.to_string_lossy().into_owned());
            assert_eq!(std::fs::read(&temp).unwrap(), std::fs::read(&source).unwrap());
            let mut proxy = proxy;
            proxy.cleanup();
            assert!(!temp.exists(), "{} 临时副本应被清理", flag);
        }

        for flag in ["-o", "--output"] {
            let out = cwd.join(format!("镖人_全参数_{}.mkv", std::process::id()));
            let args = vec!["fake.exe".to_string(), flag.to_string(), out.to_string_lossy().into_owned()];
            let (_, proxy) = PathProxy::apply(&args, &cwd).unwrap();
            assert!(proxy.unwrap().temp_output.is_some(), "{} 应触发输出代理", flag);
        }

        for (flag, value) in [
            ("-m", "D:\\镖人\\models"),
            ("--model", "D:\\镖人\\models"),
            ("--cache-dir", "D:\\镖人\\cache"),
            ("--reference-short-edge", "镖人"),
            ("--reference-video-short-edge", "镖人"),
            ("--estimate-memory", "镖人"),
        ] {
            let args = vec!["fake.exe".to_string(), flag.to_string(), value.to_string()];
            let (rewritten, proxy) = PathProxy::apply(&args, &cwd).unwrap();
            assert_eq!(rewritten, args, "{} 必须逐字不变", flag);
            assert!(proxy.is_none(), "{} 不得触发代理", flag);
        }
        let _ = std::fs::remove_file(&source);
    }


    #[test]
    fn path_proxy_skips_flag_like_prompt_values() {
        let cwd = std::env::temp_dir();
        let out = cwd.join(format!("镖人_提示词等于flag_{}.mkv", std::process::id()));
        let args = vec![
            "fake.exe".to_string(),
            "-p".to_string(),
            "-i".to_string(),
            "-o".to_string(),
            out.to_string_lossy().into_owned(),
        ];
        let (rewritten, proxy) = PathProxy::apply(&args, &cwd).unwrap();
        assert_eq!(rewritten[2], "-i", "提示词值必须原样保留");
        let proxy = proxy.expect("中文输出路径仍必须被代理");
        assert_eq!(proxy.real_output.as_ref(), Some(&out));
        assert!(proxy.temp_output.is_some());
        assert_ne!(rewritten[4], args[4], "输出路径必须改写为 ASCII 临时路径");
        assert!(rewritten[4].chars().all(|c| c.is_ascii()));
    }


    #[test]
    #[ignore = "需要真实 CLI / 模型 / 中文 WAV，手动 --ignored 执行"]
    fn real_machine_ref2va_chinese_reference_audio() {
        let app_root = PathBuf::from(r"C:\ProtableApp\ncnn vulkan CC");
        let exe = app_root
            .join("h3-ncnn-vulkan-20261210-windows")
            .join("h3-ncnn-vulkan.exe");
        let reference = PathBuf::from(r"D:\镖人\刀马2.wav");
        if !exe.is_file() || !reference.is_file() {
            eprintln!("[真机] CLI/WAV 不存在，跳过：{} / {}", exe.display(), reference.display());
            return;
        }
        let exe_text = exe.to_string_lossy().into_owned();
        let cn_dir = std::env::temp_dir().join(format!("镖人_音频代理_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&cn_dir);
        let out_text = cn_dir
            .join(format!("估算_{}.mkv", std::process::id()))
            .to_string_lossy()
            .into_owned();

        let cfg = json!({
            "prompts": ["a warrior rides in the wind"],
            "output": out_text,
            "mode": "ref2va",
            "refAudios": [reference.to_string_lossy().into_owned()],
            "referenceShortEdge": 512,
            "referenceVideoShortEdge": 416,
            "size": "256,256", "sizeExplicit": true, "frames": 22,
            "scheduler": 50, "seed": 42, "modelDir": "models/h3",
            "roughMode": 0, "kvCacheMib": 6144, "ramBudget": 0, "vramBudget": 0,
            "estimateMemory": true,
        });
        let built = crate::commands::build::build_video_command(&cfg, &exe_text);
        assert!(built.errors.is_empty(), "cfg 应合法: {:?}", built.errors);
        assert!(built.args.iter().any(|item| item.contains("刀马2.wav")), "队列快照应保留中文 WAV");
        let manager = ProcessManager::default();
        assert_eq!(manager.run(&built.args, &app_root, &built.preview, vec![])["ok"], true);
        let deadline = Instant::now() + std::time::Duration::from_secs(300);
        loop {
            if !manager.is_running() && manager.state.lock().unwrap().result.is_some() {
                break;
            }
            if Instant::now() > deadline {
                panic!("真机 ref2va 估算 300 秒未完成");
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        let poll = manager.poll_logs();
        let lines = poll["lines"].as_array().unwrap();
        eprintln!("[真机] result={:?}", poll["result"]);
        for line in lines {
            eprintln!("[真机] {:?}", line);
        }
        assert_eq!(poll["result"]["code"], 0, "中文参考音频不应再 0xC0000409: {:?}", poll["result"]);
        assert!(lines.iter().any(|line| {
            line[1].as_str().unwrap_or_default().contains("参考音频×1")
        }), "应记录参考音频代理");
        assert!(!lines.iter().any(|line| {
            line[1].as_str().unwrap_or_default().contains("[日志读取异常]")
        }), "真机日志不应出现 UTF-8 读取异常");
        assert!(reference.is_file(), "原始中文 WAV 不得被删除");
        let leftovers: Vec<PathBuf> = std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .filter_map(|entry| entry.ok().map(|item| item.path()))
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("h3ref_") && name.ends_with(".wav"))
            })
            .collect();
        assert!(leftovers.is_empty(), "临时 WAV 副本必须清理: {:?}", leftovers);
    }


    #[test]
    fn headless_stub_reference_audio_chinese_is_proxied_and_cleaned() {
        let cwd = std::env::temp_dir();
        let tag = format!("{}", std::process::id());
        let chinese_wav = cwd.join(format!("h3_刀马_参考_{}.wav", tag));
        let ascii_wav = cwd.join(format!("h3_ref_ascii_{}.wav", tag));
        let argv_log = cwd.join(format!("h3_argv_log_{}.txt", tag));
        std::fs::write(&chinese_wav, b"RIFFstub-audio-payload").unwrap();
        std::fs::write(&ascii_wav, b"RIFFstub-audio-payload").unwrap();
        let _ = std::fs::remove_file(&argv_log);

        #[cfg(windows)]
        let stub = {
            let path = cwd.join(format!("h3_echo_argv_{}.bat", tag));
            let body = format!(
                "@echo off\r\n> \"{}\" (for %%a in (%*) do @echo %%a)\r\n>> \"{}\" (for %%a in (%*) do @if exist %%a @echo EXISTS=%%a)\r\n",
                argv_log.to_string_lossy(),
                argv_log.to_string_lossy()
            );
            std::fs::write(&path, body).unwrap();
            path.to_string_lossy().into_owned()
        };
        #[cfg(not(windows))]
        let stub = {
            let path = cwd.join(format!("h3_echo_argv_{}.sh", tag));
            let body = format!(
                "#!/bin/sh\n: > \"{}\"\nfor a in \"$@\"; do echo \"$a\" >> \"{}\"; done\nfor a in \"$@\"; do [ -f \"$a\" ] && echo \"EXISTS=$a\" >> \"{}\"; done\n",
                argv_log.to_string_lossy(),
                argv_log.to_string_lossy(),
                argv_log.to_string_lossy()
            );
            std::fs::write(&path, body).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            path.to_string_lossy().into_owned()
        };

        let wait_done = |manager: &ProcessManager| {
            let deadline = Instant::now() + std::time::Duration::from_secs(10);
            while !manager.is_running() && manager.state.lock().unwrap().result.is_none() {
                if Instant::now() > deadline {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let deadline = Instant::now() + std::time::Duration::from_secs(10);
            while manager.is_running() || manager.state.lock().unwrap().result.is_none() {
                if Instant::now() > deadline {
                    panic!("stub CLI 未在 10 秒内完成");
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };


        let manager = ProcessManager::default();
        let args = vec![
            stub.clone(),
            "-t".to_string(),
            "ref2va".to_string(),
            "--reference-audio".to_string(),
            chinese_wav.to_string_lossy().into_owned(),
        ];
        let snapshot = args.clone();
        assert_eq!(manager.run(&args, &cwd, "$ stub-cn", vec![])["ok"], true);
        assert_eq!(args, snapshot, "入参 argv 不得被改写");
        wait_done(&manager);
        let poll = manager.poll_logs();
        assert_eq!(poll["result"]["code"], 0);
        assert!(poll["lines"].as_array().unwrap().iter().any(|line| {
            line[1].as_str().unwrap_or_default().contains("参考音频×1")
        }), "日志应记录参考音频代理: {:?}", poll["lines"]);

        let captured = std::fs::read_to_string(&argv_log).unwrap();
        let audio_line = captured
            .lines()
            .find(|line| line.ends_with(".wav"))
            .expect("stub 应记录参考音频 argv");
        assert!(audio_line.chars().all(|c| c.is_ascii()), "传给 CLI 的参考音频路径必须纯 ASCII: {}", audio_line);
        assert!(audio_line.contains("h3ref_"), "应使用 h3ref_ 临时命名: {}", audio_line);
        let temp_audio = PathBuf::from(audio_line);
        assert!(captured.lines().any(|line| line == format!("EXISTS={}", audio_line)), "CLI 运行期间临时副本必须存在");
        assert!(!temp_audio.exists(), "结算后临时副本必须清理");
        assert!(chinese_wav.is_file(), "原始中文 WAV 不得被删除");
        assert_eq!(std::fs::read(&chinese_wav).unwrap(), b"RIFFstub-audio-payload");


        let _ = std::fs::remove_file(&argv_log);
        let manager2 = ProcessManager::default();
        let args2 = vec![stub, "--reference-audio".to_string(), ascii_wav.to_string_lossy().into_owned()];
        assert_eq!(manager2.run(&args2, &cwd, "$ stub-ascii", vec![])["ok"], true);
        wait_done(&manager2);
        let poll2 = manager2.poll_logs();
        assert!(!poll2["lines"].as_array().unwrap().iter().any(|line| {
            line[1].as_str().unwrap_or_default().contains("路径代理")
        }), "ASCII 路径不得触发代理: {:?}", poll2["lines"]);
        let captured2 = std::fs::read_to_string(&argv_log).unwrap();
        assert!(captured2.lines().any(|line| line == ascii_wav.to_string_lossy()), "ASCII 路径应逐字进入 argv");
        assert!(!captured2.contains("h3ref_"), "ASCII 路径不得产生 h3ref_ 临时文件");
        assert!(ascii_wav.is_file());

        for path in [&chinese_wav, &ascii_wav, &argv_log] {
            let _ = std::fs::remove_file(path);
        }
        #[cfg(windows)]
        let _ = std::fs::remove_file(cwd.join(format!("h3_echo_argv_{}.bat", tag)));
        #[cfg(not(windows))]
        let _ = std::fs::remove_file(cwd.join(format!("h3_echo_argv_{}.sh", tag)));
    }


    #[test]
    fn read_lines_tolerates_invalid_utf8_bytes() {
        let manager = ProcessManager::default();
        let stream = std::io::Cursor::new(b"normal-line\nGBK-\xff\xfe-tail\n".to_vec());
        read_lines(Some(stream), "o", &manager.state);
        let lines = manager.poll_logs()["lines"].clone();
        let texts: Vec<&str> = lines
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line[1].as_str().unwrap())
            .collect();
        assert_eq!(texts.len(), 2, "非法字节不得吞掉后续日志行: {:?}", texts);
        assert_eq!(texts[0], "normal-line");
        assert_eq!(texts[1], "GBK-\u{FFFD}\u{FFFD}-tail");
        assert!(!texts.iter().any(|text| text.contains("[日志读取异常]")));
    }
}
