

use std::collections::HashMap;
use std::sync::RwLock;

use serde_json::{json, Value};
use tauri::{AppHandle, Manager, RunEvent, WindowEvent as TauriWindowEvent};


pub mod bootstrap;

pub mod commands;
pub mod config;
pub mod constants;

pub mod diagnostics;

pub mod download;
pub mod engine;

pub mod events;

pub mod hardware;
pub mod lifecycle;

pub mod net;

pub mod process;

pub mod queue;

pub mod single_instance;
pub mod skills;

pub mod tray;

pub mod util;

pub mod update;

pub mod gui_update;

pub mod vulkan;

pub mod vulkan_native;


#[cfg(test)]
mod tests;


#[allow(unused_imports)]
use commands::window::{
    force_close, get_window_backdrop, get_window_transparency, hide_to_tray, on_window_state,
    set_window_backdrop, set_window_transparency, win_maximize, win_minimize, win_restore,
    win_state, win_toggle_maximize,
};
use lifecycle::{confirm_close_cancel, confirm_force_close, set_busy};


pub use constants::{APP_TITLE, VERSION};


pub use config::Config;


pub use process::ProcessManager;


pub type UpdateChecker = update::runtime::RuntimeChecker;


pub use events::EventBus;


pub struct AppState {
    pub config: RwLock<Config>,


    pub config_store: std::sync::Arc<config::store::ConfigStore>,

    pub downloader: std::sync::Arc<download::DownloadManager>,
    pub process: ProcessManager,

    pub queue: std::sync::Arc<queue::QueueManager>,
    pub checker: UpdateChecker,

    pub bus: std::sync::Arc<EventBus>,

    pub backdrop: RwLock<commands::window::BackdropState>,


    pub close_guard: std::sync::Arc<lifecycle::CloseGuardState>,


    pub cli_override: RwLock<HashMap<String, commands::app::CliOverride>>,

    pub gui_update: std::sync::Arc<gui_update::GuiUpdateState>,

    pub tray_available: std::sync::atomic::AtomicBool,

    pub ui_heartbeat: std::sync::Mutex<std::time::Instant>,

    pub queue_driver_active: std::sync::atomic::AtomicBool,

    pub queue_driver_seq: std::sync::atomic::AtomicU64,

    pub queue_last_result: std::sync::Mutex<Option<Value>>,
}

impl AppState {

    pub fn new(app: AppHandle) -> Self {


        let bus = std::sync::Arc::new(EventBus::new(app));

        let (event_sender, _event_task) = bus.channel();

        let close_guard = std::sync::Arc::new(lifecycle::CloseGuardState::default());

        let config_store = std::sync::Arc::new(config::store::ConfigStore::default_path());
        let downloader = std::sync::Arc::new(
            download::DownloadManager::new(
                config_store.clone(),
                Some(bus.clone()),
                crate::constants::app_dir(),
            )
            .with_busy_guard(close_guard.clone()),
        );


        downloader.restore_tasks();

        let queue = std::sync::Arc::new(queue::QueueManager::new(crate::constants::queue_path()));
        queue.restore();

        let startup_backdrop_mode = commands::window::startup_mode(&config_store);
        Self {
            config: RwLock::new(Config::default()),
            config_store,
            downloader,
            process: ProcessManager::with_sender(event_sender),
            queue,
            checker: UpdateChecker::default(),
            bus,


            backdrop: RwLock::new(commands::window::BackdropState {
                mode: startup_backdrop_mode,
                applied: false,
                supported: true,
            }),
            close_guard,
            cli_override: RwLock::new(HashMap::new()),
            gui_update: std::sync::Arc::new(gui_update::GuiUpdateState::default()),
            tray_available: std::sync::atomic::AtomicBool::new(false),
            ui_heartbeat: std::sync::Mutex::new(std::time::Instant::now()),
            queue_driver_active: std::sync::atomic::AtomicBool::new(false),
            queue_driver_seq: std::sync::atomic::AtomicU64::new(0),
            queue_last_result: std::sync::Mutex::new(None),
        }
    }
}


pub fn bootstrap_win32() {
    diagnostics::log("bootstrap_win32:enter");
    bootstrap::run();
    diagnostics::log("bootstrap_win32:exit_ok");
}


#[tauri::command(rename = "getAppInfo")]
fn get_app_info() -> Value {
    json!({"ok": true, "title": APP_TITLE, "version": VERSION})
}


pub fn run() {
    diagnostics::log("run:enter builder");
    gui_update::cleanup_stale_staging();
    let app = tauri::Builder::default()

        .invoke_handler(tauri::generate_handler![

            get_app_info,

            set_window_backdrop, set_window_transparency,
            get_window_backdrop, get_window_transparency,
            win_minimize, win_maximize, win_restore, win_toggle_maximize,
            win_state, on_window_state, set_busy,
            confirm_force_close, confirm_close_cancel,

            commands::app::save_config, commands::app::load_config,
            commands::app::get_cli_info, commands::app::pick_cli,
            commands::app::show_help, commands::app::list_vulkan_devices,
            commands::app::list_native_vulkan_devices,
            commands::app::run_command,
            commands::app::stop_process, commands::app::poll_logs,
            commands::app::get_update_state, commands::app::poll_update_events,
            commands::app::request_close, hide_to_tray, force_close,
            commands::app::bind_window, commands::app::apply_startup_transparency,
            commands::app::ui_log,

            commands::queue::queue_enqueue, commands::queue::queue_list,
            commands::queue::queue_pause, commands::queue::queue_resume,
            commands::queue::queue_stop_task, commands::queue::queue_delete,
            commands::queue::queue_move, commands::queue::queue_reorder,
            commands::queue::queue_next, commands::queue::queue_finish,
            commands::queue::queue_clear_finished,

            commands::update::get_github_mirror, commands::update::set_github_mirror,
            commands::update::set_source, commands::update::set_workflows,
            commands::update::set_verify_sha256, commands::update::set_max_concurrent,
            commands::update::get_download_concurrency, commands::update::set_download_concurrency,
            commands::update::set_keep_old_versions, commands::update::set_manual_version,
            commands::update::check_now, commands::update::check_now_engine,
            commands::update::resolve_prompt, commands::update::clear_snooze,
            commands::update::clear_ignore, commands::update::enqueue_download,
            commands::update::enqueue_download_engine, commands::update::set_source_engine,
            commands::update::set_selected_groups, commands::update::pause_download,
            commands::update::cancel_download, commands::update::delete_download_task,
            commands::update::retry_download, commands::update::clear_finished_downloads,
            commands::update::get_engine_state, commands::update::open_download_page,
            commands::update::choose_location, commands::update::confirm_location,

            commands::bridge::build_command, commands::bridge::browse_config,
            commands::bridge::list_dir, commands::bridge::normalize_path,
            commands::bridge::remember_dir, commands::bridge::pick_files,
            commands::bridge::pick_folder, commands::bridge::pick_save_file,

            commands::extras::open_output, commands::extras::hw_snapshot,

            commands::extras::scan_loras, commands::extras::read_image_data_url,
            commands::extras::skill_list, commands::extras::skill_create,
            commands::extras::skill_delete, commands::extras::skill_export,
            commands::extras::skill_import_zip, commands::extras::skill_import_folder,
            commands::extras::skill_import_file, commands::extras::skill_install_url,

            commands::app_update::app_update_status,
            commands::app_update::app_update_check,
            commands::app_update::app_update_download,
            commands::app_update::app_update_apply
        ])
        .on_window_event(|window, event| {
            if let TauriWindowEvent::CloseRequested { api, .. } = event {
                let app_handle = window.app_handle();
                if let Some(state) = app_handle.try_state::<AppState>() {
                    if !state.close_guard.should_force_exit() {
                        api.prevent_close();
                        crate::tray::show_main_window(app_handle);
                        diagnostics::log(format!(
                            "window:close_requested label={} action=confirm",
                            window.label()
                        ));
                        lifecycle::emit_close_confirm(state.inner());
                    }
                }
            }
        })        .build(tauri::generate_context!())
        .unwrap_or_else(|error| {
            diagnostics::log(format!("run:build_failed={}", error));
            panic!("Tauri 应用构建失败: {}", error);
        });


    diagnostics::log("run:post_build_init_enter");
    let (removed, remaining) = lifecycle::startup_cleanup_pending_files();
    diagnostics::log(format!(
        "run:post_build_cleanup removed={} remaining={}",
        removed, remaining
    ));
    let handle = app.handle().clone();
    app.manage(AppState::new(handle.clone()));
    match tray::setup(&handle) {
        Ok(()) => {
            if let Some(state) = handle.try_state::<AppState>() {
                state
                    .tray_available
                    .store(true, std::sync::atomic::Ordering::SeqCst);
            }
            diagnostics::log("tray:setup_ok");
        }
        Err(error) => diagnostics::log(format!("tray:setup_failed={}", error)),
    }
    queue::driver::spawn(handle.clone());
    diagnostics::log("run:state_managed_pre_run");
    diagnostics::log("run:entering event loop");

    app.run(|app_handle, event| {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static EVENT_TICK: AtomicUsize = AtomicUsize::new(0);
        let tick = EVENT_TICK.fetch_add(1, Ordering::Relaxed);
        if tick < 5 {
            diagnostics::log(format!("run:event_tick {}", tick));
        }
        match &event {
            RunEvent::Ready => {
                diagnostics::log("run:event Ready");


                let state = app_handle.state::<AppState>();
                let _ = commands::window::startup_apply(state.inner());
            }
            RunEvent::Resumed => diagnostics::log("run:event Resumed"),
            RunEvent::ExitRequested { api, code, .. } => {
                let state = app_handle.state::<AppState>();
                diagnostics::log(format!(
                    "run:event ExitRequested code={:?} busy={} force_exit={}",
                    code,
                    state.close_guard.is_busy(),
                    state.close_guard.should_force_exit()
                ));

                lifecycle::on_exit_requested(app_handle, api, state.inner());
            }
            RunEvent::WindowEvent { label, event, .. } => match event {
                TauriWindowEvent::CloseRequested { .. } => {
                    diagnostics::log(format!("run:event WindowCloseRequested label={}", label));
                }
                TauriWindowEvent::Destroyed => {
                    diagnostics::log(format!("run:event WindowDestroyed label={}", label));
                }
                _ => {}
            },
            RunEvent::Exit => {

                let state = app_handle.state::<AppState>();
                // 退出兜底：任何退出路径都终止 CLI 子进程并清理 PathProxy 临时文件。
                state.process.shutdown_for_exit();
                state.downloader.persist_now();

                state.queue.persist_now();
                diagnostics::log("run:event Exit");
            }
            _ => {}
        }
    });
    diagnostics::log("run:event_loop_returned");
}
