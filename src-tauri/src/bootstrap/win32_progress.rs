

use std::ffi::c_void;

use super::webview2::{
    download_bootstrapper, silent_install, Choice, WEBVIEW2_BUTTON_DOWNLOAD,
    WEBVIEW2_BUTTON_SPECIFY, WEBVIEW2_DIALOG_TITLE, WEBVIEW2_PROGRESS_TITLE, WEBVIEW2_PROMPT_TEXT,
};


#[repr(C)]
struct WndClassW {
    style: u32,
    lpfn_wnd_proc: Option<unsafe extern "system" fn(isize, u32, usize, isize) -> isize>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: isize,
    h_icon: isize,
    h_cursor: isize,
    hbr_background: isize,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
}

#[repr(C)]
#[derive(Default)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Default)]
struct Msg {
    hwnd: isize,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt: Point,
}

#[repr(C)]
#[derive(Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct InitCommonControlsEx {
    size: u32,
    icc: u32,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(wc: *const WndClassW) -> u16;
    fn LoadCursorW(h_instance: isize, cursor_name: isize) -> isize;
    fn CreateWindowExW(
        ex_style: u32, class_name: *const u16, window_name: *const u16, style: u32,
        x: i32, y: i32, width: i32, height: i32, parent: isize, menu: isize,
        instance: isize, param: *mut c_void,
    ) -> isize;
    fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn GetMessageW(msg: *mut Msg, hwnd: isize, min: u32, max: u32) -> i32;
    fn PeekMessageW(msg: *mut Msg, hwnd: isize, min: u32, max: u32, remove: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
    fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
    fn SendMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn DestroyWindow(hwnd: isize) -> i32;
    fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
    fn UpdateWindow(hwnd: isize) -> i32;
    fn GetWindowRect(hwnd: isize, rect: *mut Rect) -> i32;
    fn MoveWindow(hwnd: isize, x: i32, y: i32, w: i32, h: i32, repaint: i32) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn IsWindow(hwnd: isize) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(module_name: *const u16) -> isize;
}

#[link(name = "comctl32")]
extern "system" {
    fn InitCommonControlsEx(icc: *const InitCommonControlsEx) -> i32;
}

const WM_DESTROY: u32 = 0x0002;
const WM_CLOSE: u32 = 0x0010;
const WM_COMMAND: u32 = 0x0111;
const WM_USER: u32 = 0x0400;
const WM_APP: u32 = 0x8000;
const PBM_SETPOS: u32 = WM_USER + 2;
const PBM_SETRANGE32: u32 = WM_USER + 6;
const WV2_PROGRESS: u32 = WM_APP + 2;
const WV2_DONE: u32 = WM_APP + 3;
const WM_WAKE: u32 = WM_APP + 4;

const WS_CHILD: u32 = 0x40000000;
const WS_VISIBLE: u32 = 0x10000000;
const WS_CAPTION: u32 = 0x00C00000;
const WS_SYSMENU: u32 = 0x00080000;
const WS_BORDER: u32 = 0x00800000;
const WS_POPUP: u32 = 0x80000000;
const WS_EX_DLGMODALFRAME: u32 = 0x00000001;
const SS_LEFT: u32 = 0x0000;
const BS_DEFPUSHBUTTON: u32 = 0x0001;
const ID_SPECIFY: usize = 1001;
const ID_DOWNLOAD: usize = 1002;
const ID_ACTION: usize = 2001;
const PM_REMOVE: u32 = 0x0001;
const SW_SHOW: i32 = 5;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn center_window(hwnd: isize) {
    unsafe {
        let mut rect = Rect::default();
        if GetWindowRect(hwnd, &mut rect) == 1 {
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            let sx = GetSystemMetrics(0);
            let sy = GetSystemMetrics(1);
            let _ = SetCursorPos(sx / 2, sy / 2);
            let _ = MoveWindow(hwnd, (sx - w) / 2, (sy - h) / 2, w, h, 1);
        }
    }
}

struct ChoiceState {
    result: Choice,
    closed: bool,
}


thread_local! {
    static CHOICE_STATE_PTR: std::cell::Cell<*mut ChoiceState> =
        const { std::cell::Cell::new(std::ptr::null_mut()) };
    static PROGRESS_STATE_PTR: std::cell::Cell<*mut ProgressShared> =
        const { std::cell::Cell::new(std::ptr::null_mut()) };
}

unsafe extern "system" fn choice_wndproc(
    hwnd: isize, message: u32, wparam: usize, lparam: isize,
) -> isize {
    let state = CHOICE_STATE_PTR.with(|c| c.get());
    if message == WM_COMMAND {
        let command = wparam & 0xFFFF;
        if !state.is_null() {
            if command == ID_SPECIFY {
                (*state).result = Choice::Specify;
            } else if command == ID_DOWNLOAD {
                (*state).result = Choice::Download;
            }
            if (*state).result != Choice::None {
                let _ = PostMessageW(hwnd, WM_WAKE, 0, 0);
            }
        }
        return 0;
    }
    if message == WM_CLOSE {
        if !state.is_null() {
            (*state).closed = true;
        }
        let _ = PostMessageW(hwnd, WM_WAKE, 0, 0);
        return 0;
    }

    if message == WM_WAKE || message == WM_DESTROY {
        return 0;
    }
    DefWindowProcW(hwnd, message, wparam, lparam)
}


pub fn choice_dialog() -> Choice {
    unsafe {
        let class_name = wide("H3GuiWebview2Choice");
        let hinst = GetModuleHandleW(std::ptr::null());
        let wc = WndClassW {
            style: 0,
            lpfn_wnd_proc: Some(choice_wndproc),
            cb_cls_extra: 0,
            cb_wnd_extra: std::mem::size_of::<*mut ChoiceState>() as i32,
            h_instance: hinst,
            h_icon: 0,
            h_cursor: LoadCursorW(0, 32512),
            hbr_background: 0,
            lpsz_menu_name: std::ptr::null(),
            lpsz_class_name: class_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let mut state = ChoiceState { result: Choice::None, closed: false };
        let title = wide(WEBVIEW2_DIALOG_TITLE);
        let hwnd = CreateWindowExW(
            WS_EX_DLGMODALFRAME, class_name.as_ptr(), title.as_ptr(),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_BORDER,
            200, 200, 520, 190, 0, 0, hinst,
            &mut state as *mut _ as *mut c_void,
        );
        if hwnd == 0 {
            return Choice::None;
        }
        let text = wide(WEBVIEW2_PROMPT_TEXT);
        let _ = CreateWindowExW(
            0, wide("Static").as_ptr(), text.as_ptr(),
            WS_CHILD | WS_VISIBLE | SS_LEFT, 22, 22, 476, 74, hwnd, 10, hinst,
            std::ptr::null_mut(),
        );
        let specify = wide(WEBVIEW2_BUTTON_SPECIFY);
        let _ = CreateWindowExW(
            0, wide("Button").as_ptr(), specify.as_ptr(),
            WS_CHILD | WS_VISIBLE, 146, 122, 104, 34, hwnd, ID_SPECIFY as isize, hinst,
            std::ptr::null_mut(),
        );
        let download = wide(WEBVIEW2_BUTTON_DOWNLOAD);
        let _ = CreateWindowExW(
            0, wide("Button").as_ptr(), download.as_ptr(),
            WS_CHILD | WS_VISIBLE | BS_DEFPUSHBUTTON, 270, 122, 104, 34,
            hwnd, ID_DOWNLOAD as isize, hinst, std::ptr::null_mut(),
        );
        CHOICE_STATE_PTR.with(|c| c.set(&mut state as *mut _));
        center_window(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);

        let mut msg = Msg::default();
        while state.result == Choice::None && !state.closed {
            let received = GetMessageW(&mut msg, 0, 0, 0);
            if received <= 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let result = state.result;
        if IsWindow(hwnd) == 1 {
            let _ = DestroyWindow(hwnd);
        }
        result
    }
}


pub fn pick_installer() -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .add_filter("可执行文件", &["exe"])
        .set_title("指定 WebView2 安装包")
        .pick_file()
}

struct ProgressShared {

    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

unsafe extern "system" fn progress_wndproc(
    hwnd: isize, message: u32, wparam: usize, lparam: isize,
) -> isize {
    let shared = PROGRESS_STATE_PTR.with(|c| c.get());
    match message {
        WM_COMMAND => {
            if (wparam & 0xFFFF) == ID_ACTION && !shared.is_null() {
                use std::sync::atomic::Ordering;
                (*shared).cancel.store(true, Ordering::SeqCst);
            }
            0
        }
        WV2_PROGRESS => 0,
        WV2_DONE => {
            let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
            0
        }
        WM_CLOSE | WM_DESTROY => 0,
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}


pub fn install_flow(installer: &std::path::Path, need_download: bool) -> Result<bool, String> {
    unsafe {
        let icc = InitCommonControlsEx {
            size: std::mem::size_of::<InitCommonControlsEx>() as u32,
            icc: 0x20,
        };
        let _ = InitCommonControlsEx(&icc);

        let class_name = wide("H3GuiWebview2Progress");
        let hinst = GetModuleHandleW(std::ptr::null());
        let wc = WndClassW {
            style: 0,
            lpfn_wnd_proc: Some(progress_wndproc),
            cb_cls_extra: 0,
            cb_wnd_extra: std::mem::size_of::<*mut ProgressShared>() as i32,
            h_instance: hinst,
            h_icon: 0,
            h_cursor: LoadCursorW(0, 32512),
            hbr_background: 0,
            lpsz_menu_name: std::ptr::null(),
            lpsz_class_name: class_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let cancel_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut shared = ProgressShared {
            cancel: cancel_flag.clone(),
        };
        let title = wide(WEBVIEW2_PROGRESS_TITLE);
        let hwnd = CreateWindowExW(
            WS_EX_DLGMODALFRAME, class_name.as_ptr(), title.as_ptr(),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_BORDER,
            200, 200, 480, 180, 0, 0, hinst,
            &mut shared as *mut _ as *mut c_void,
        );
        if hwnd == 0 {
            return Err("无法创建原生进度窗口".to_string());
        }
        let _status = CreateWindowExW(
            0, wide("Static").as_ptr(), wide("正在准备…").as_ptr(),
            WS_CHILD | WS_VISIBLE | SS_LEFT, 24, 20, 432, 26, hwnd, 11, hinst,
            std::ptr::null_mut(),
        );
        let bar = CreateWindowExW(
            0, wide("msctls_progress32").as_ptr(), std::ptr::null(),
            WS_CHILD | WS_VISIBLE, 24, 62, 432, 22, hwnd, 12, hinst,
            std::ptr::null_mut(),
        );
        let _ = CreateWindowExW(
            0, wide("Button").as_ptr(), wide("取消").as_ptr(),
            WS_CHILD | WS_VISIBLE, 188, 112, 104, 32, hwnd, ID_ACTION as isize, hinst,
            std::ptr::null_mut(),
        );
        if bar != 0 {
            let _ = SendMessageW(bar, PBM_SETRANGE32, 0, 100);
            let _ = SendMessageW(bar, PBM_SETPOS, 0, 0);
        }

        use std::sync::atomic::Ordering;
        let worker_cancel = cancel_flag.clone();
        let installer_owned = installer.to_path_buf();

        let worker_done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_done_flag = worker_done.clone();
        let bar_hwnd = bar;
        let worker = std::thread::spawn(move || -> Result<bool, String> {
            if need_download {
                let pct = |value: u32| {

                    if bar_hwnd != 0 {
                        let _ = PostMessageW(bar_hwnd, PBM_SETPOS, value as usize, 0);
                    }
                };
                if let Err(e) = download_bootstrapper(&installer_owned, &worker_cancel, pct) {
                    worker_done_flag.store(true, Ordering::SeqCst);
                    let _ = PostMessageW(hwnd, WV2_DONE, 0, 0);
                    return if e == "已取消" { Ok(false) } else { Err(e) };
                }
            }
            let code = match silent_install(&installer_owned) {
                Ok(code) => code,
                Err(err) => {

                    worker_done_flag.store(true, Ordering::SeqCst);
                    let _ = PostMessageW(hwnd, WV2_DONE, 0, 0);
                    return Err(err);
                }
            };
            let ok = code == 0;
            worker_done_flag.store(true, Ordering::SeqCst);
            let _ = PostMessageW(hwnd, WV2_DONE, if ok { 1 } else { 0 }, 0);
            Ok(ok)
        });

        PROGRESS_STATE_PTR.with(|c| c.set(&mut shared as *mut _));
        center_window(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);


        let mut msg = Msg::default();
        while PeekMessageW(&mut msg, 0, 0, 0, PM_REMOVE) != 0 {}
        loop {
            let received = GetMessageW(&mut msg, 0, 0, 0);
            if received <= 0 {
                break;
            }
            if msg.message == WM_CLOSE {
                if worker_done.load(Ordering::SeqCst) {
                    break;
                }

                cancel_flag.store(true, Ordering::SeqCst);
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if cancel_flag.load(Ordering::SeqCst) {
                shared.cancel.store(true, Ordering::SeqCst);
            }
        }
        let result = worker.join().unwrap_or(Err("安装线程异常".to_string()))?;
        if IsWindow(hwnd) == 1 {
            let _ = DestroyWindow(hwnd);
        }
        let _ = (_status, bar);
        Ok(result)
    }
}
