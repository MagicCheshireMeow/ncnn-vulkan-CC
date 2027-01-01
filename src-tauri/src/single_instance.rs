use std::sync::atomic::{AtomicIsize, Ordering};

static MUTEX_HANDLE: AtomicIsize = AtomicIsize::new(0);

fn focus_existing_window() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(class_name: *const u16, window_name: *const u16) -> isize;
        fn ShowWindow(hwnd: isize, cmd_show: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
    }
    const SW_RESTORE: i32 = 9;
    let title: Vec<u16> = format!("{} {}\0", crate::constants::APP_TITLE, crate::constants::VERSION)
        .encode_utf16()
        .collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if hwnd == 0 {
            return false;
        }
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
        true
    }
}

/// 单实例保护：已有实例运行时恢复并置前已有窗口，当前进程不再创建第二个窗口/托盘。
pub fn ensure_primary() -> bool {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn CreateMutexW(
                attributes: *const std::ffi::c_void,
                initial_owner: i32,
                name: *const u16,
            ) -> isize;
            fn GetLastError() -> u32;
        }
        const ERROR_ALREADY_EXISTS: u32 = 183;
        let name: Vec<u16> = format!(
            "Local\\{}-SingleInstance\0",
            crate::constants::APP_TITLE
        )
        .encode_utf16()
        .collect();
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle == 0 {
            crate::diagnostics::log("single_instance:create_mutex_failed fail_open");
            return true;
        }
        let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if !already_exists {
            MUTEX_HANDLE.store(handle, Ordering::SeqCst);
            return true;
        }
        let mut focused = false;
        for _ in 0..30 {
            focused = focus_existing_window();
            if focused {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(120));
        }
        crate::diagnostics::log(format!(
            "single_instance:secondary existing_focused={}",
            focused
        ));
        false
    }
    #[cfg(not(windows))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_title_matches_window_title_format() {
        let expected = format!("{} {}", crate::constants::APP_TITLE, crate::constants::VERSION);
        assert_eq!(expected, "ncnn vulkan CC 3.14.0");
    }

    #[test]
    fn mutex_handle_constant_default_is_zero() {
        assert_eq!(MUTEX_HANDLE.load(Ordering::SeqCst), 0);
    }
}
