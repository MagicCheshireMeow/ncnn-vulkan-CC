use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

use crate::AppState;


pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}


pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let show_i = MenuItem::with_id(app, "tray-show", "显示主窗口", true, None::<&str>)?;
    let quit_i = MenuItem::with_id(app, "tray-quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show_i, &quit_i])?;
    let mut builder = TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip(crate::constants::APP_TITLE)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "tray-show" => show_main_window(app),
            "tray-quit" => {
                show_main_window(app);
                if let Some(state) = app.try_state::<AppState>() {
                    crate::lifecycle::emit_close_confirm(state.inner());
                }
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}


#[cfg(target_os = "windows")]
pub fn force_hide_window(window: &tauri::WebviewWindow) {
    #[link(name = "user32")]
    extern "system" {
        fn ShowWindow(hwnd: isize, ncmdshow: i32) -> i32;
    }
    const SW_HIDE: i32 = 0;
    if let Ok(hwnd) = window.hwnd() {
        unsafe {
            ShowWindow(hwnd.0 as isize, SW_HIDE);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn force_hide_window(_window: &tauri::WebviewWindow) {}