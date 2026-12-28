use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{HGLOBAL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_SYSTEMBACKDROP_TYPE, DWM_WINDOW_CORNER_PREFERENCE, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW,
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, MonitorFromWindow,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GLOBAL_ALLOC_FLAGS, GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    DefSubclassProc, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PICKFOLDERS, FileOpenDialog,
    FileSaveDialog, IFileOpenDialog, IFileSaveDialog, SIGDN_FILESYSPATH, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GWL_EXSTYLE, GWL_STYLE, GetCursorPos, GetWindowLongPtrW, GetWindowRect, HHOOK,
    HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed,
    KillTimer, MINMAXINFO, MSLLHOOKSTRUCT, NCCALCSIZE_PARAMS, SIZE_MAXIMIZED, SIZE_RESTORED,
    SM_CXFRAME, SM_CXPADDEDBORDER, SM_CYFRAME, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    GetWindowThreadProcessId, SendMessageW, SetTimer, SetWindowLongPtrW, SetWindowPos,
    SetWindowsHookExW, ShowWindow, UnhookWindowsHookEx, WH_MOUSE_LL, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_CLOSE, WM_GETMINMAXINFO, WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST,
    WM_NCPAINT, WM_SIZE, WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
    WindowFromPoint,
};
use windows::core::{BOOL, HSTRING, PCWSTR};

const SUBCLASS_ID: usize = 0x5253_544D; // "RSTM"
const DRAG_TIMER_ID: usize = 0x5253_4452; // "RSDR"
const CF_UNICODETEXT: u32 = 13;

type WheelCallback = Box<dyn Fn(i16, i32, i32) + Send + Sync>;

struct SubclassRegistry {
    wheel_callbacks: HashMap<isize, WheelCallback>,
    wheel_hook: Option<isize>,
    main_hwnd: Option<isize>,
    active_drag: Option<DragState>,
}

fn registry() -> &'static Mutex<SubclassRegistry> {
    static REG: OnceLock<Mutex<SubclassRegistry>> = OnceLock::new();
    REG.get_or_init(|| {
        Mutex::new(SubclassRegistry {
            wheel_callbacks: HashMap::new(),
            wheel_hook: None,
            main_hwnd: None,
            active_drag: None,
        })
    })
}

unsafe extern "system" fn wheel_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && wparam.0 == WM_MOUSEWHEEL as usize && lparam.0 != 0 {
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let delta = ((info.mouseData >> 16) & 0xFFFF) as i16;
        let pt = info.pt;
        if let Ok(reg) = registry().lock()
            && let Some(hwnd_raw) = reg.main_hwnd
            && let Some(cb) = reg.wheel_callbacks.get(&hwnd_raw)
        {
            let hwnd = HWND(hwnd_raw as *mut c_void);
            let mut my_pid = 0u32;
            let _ = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut my_pid)) };
            let target = unsafe { WindowFromPoint(pt) };
            let mut target_pid = 0u32;
            let _ = unsafe { GetWindowThreadProcessId(target, Some(&mut target_pid)) };
            if my_pid != 0 && target_pid == my_pid {
                let mut rc = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok() {
                    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
                    let dx = ((pt.x - rc.left) as f32 / dpi) as i32;
                    let dy = ((pt.y - rc.top) as f32 / dpi) as i32;
                    cb(delta, dx, dy);
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn drag_timer_proc(hwnd: HWND, _msg: u32, id: usize, _time: u32) {
    let done = {
        let mut reg = match registry().lock() {
            Ok(r) => r,
            Err(_) => return,
        };
        let Some(state) = reg.active_drag else {
            return;
        };
        if state.hwnd != hwnd.0 as isize {
            return;
        }
        if unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } >= 0 {
            reg.active_drag = None;
            true
        } else {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                let nx = state.start_win_x + (pt.x - state.start_cursor_x);
                let ny = state.start_win_y + (pt.y - state.start_cursor_y);
                let _ = unsafe {
                    SetWindowPos(
                        hwnd,
                        None,
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    )
                };
            }
            false
        }
    };
    if done {
        let _ = unsafe { KillTimer(Some(hwnd), id) };
    }
}

pub fn register_wheel_callback(hwnd_raw: *mut c_void, cb: WheelCallback) {
    if let Ok(mut reg) = registry().lock() {
        reg.wheel_callbacks.insert(hwnd_raw as isize, cb);
        reg.main_hwnd = Some(hwnd_raw as isize);
        if reg.wheel_hook.is_none() {
            if let Ok(hhook) = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(wheel_hook_proc), None, 0) } {
                reg.wheel_hook = Some(hhook.0 as isize);
            }
        }
    }
}

pub fn unregister_wheel_callback(hwnd_raw: *mut c_void) {
    if let Ok(mut reg) = registry().lock() {
        reg.wheel_callbacks.remove(&(hwnd_raw as isize));
        if reg.main_hwnd == Some(hwnd_raw as isize) {
            reg.main_hwnd = None;
            if let Some(h) = reg.wheel_hook.take() {
                let _ = unsafe { UnhookWindowsHookEx(HHOOK(h as *mut c_void)) };
            }
        }
    }
}

unsafe fn frame_insets(hwnd: HWND) -> (i32, i32, i32, i32) {
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let style = WINDOW_STYLE(unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32);
    let ex_style = WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32);
    let mut adj = RECT::default();
    if unsafe { AdjustWindowRectExForDpi(&mut adj, style, false, ex_style, dpi) }.is_ok() {
        (-adj.left, -adj.top, adj.right, adj.bottom)
    } else {
        let pad = unsafe { GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) };
        let cx = unsafe { GetSystemMetricsForDpi(SM_CXFRAME, dpi) } + pad;
        let cy = unsafe { GetSystemMetricsForDpi(SM_CYFRAME, dpi) } + pad;
        (cx, cy, cx, cy)
    }
}

unsafe fn set_corner_preference(hwnd: HWND, maximized: bool) {
    let corner: DWM_WINDOW_CORNER_PREFERENCE = if maximized {
        DWMWCP_DONOTROUND
    } else {
        DWMWCP_ROUND
    };
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corner as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
            size_of_val(&corner) as u32,
        )
    };
}

unsafe extern "system" fn borderless_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid_subclass: usize,
    _ref_data: usize,
) -> LRESULT {
    match msg {
        WM_NCPAINT => LRESULT(0),
        WM_NCACTIVATE => unsafe { DefSubclassProc(hwnd, msg, wparam, LPARAM(-1)) },
        WM_GETMINMAXINFO => {
            let res = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            if lparam.0 != 0 {
                let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
                let mut mi = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if unsafe { GetMonitorInfoW(monitor, &mut mi).as_bool() } {
                    let (left, top, right, bottom) = unsafe { frame_insets(hwnd) };
                    let mmi = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                    mmi.ptMaxPosition.x = (mi.rcWork.left - mi.rcMonitor.left) - left;
                    mmi.ptMaxPosition.y = (mi.rcWork.top - mi.rcMonitor.top) - top;
                    mmi.ptMaxSize.x = (mi.rcWork.right - mi.rcWork.left) + left + right;
                    mmi.ptMaxSize.y = (mi.rcWork.bottom - mi.rcWork.top) + top + bottom;
                }
            }
            res
        }
        WM_NCCALCSIZE => {
            if wparam.0 != 0 {
                let zoomed = unsafe { IsZoomed(hwnd).as_bool() };
                if zoomed {
                    let params = unsafe { &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS) };
                    let monitor = unsafe {
                        MonitorFromRect(&params.rgrc[0], MONITOR_DEFAULTTONEAREST)
                    };
                    let mut mi = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if unsafe { GetMonitorInfoW(monitor, &mut mi).as_bool() } {
                        params.rgrc[0] = mi.rcWork;
                    } else {
                        let (left, top, right, bottom) = unsafe { frame_insets(hwnd) };
                        params.rgrc[0].left += left;
                        params.rgrc[0].top += top;
                        params.rgrc[0].right -= right;
                        params.rgrc[0].bottom -= bottom;
                    }
                }
                return LRESULT(0);
            }
            unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
        }
        WM_SIZE => {
            let res = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            if wparam.0 == SIZE_MAXIMIZED as usize {
                unsafe { set_corner_preference(hwnd, true) };
            } else if wparam.0 == SIZE_RESTORED as usize {
                unsafe { set_corner_preference(hwnd, false) };
            }
            res
        }
        WM_NCHITTEST => {
            let hit = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            let zoomed = unsafe { IsZoomed(hwnd).as_bool() };
            if !zoomed {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut rc = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok() {
                    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
                    let border = (6 * dpi as i32) / 96;
                    let left = x >= rc.left && x < rc.left + border;
                    let right = x <= rc.right && x > rc.right - border;
                    let top = y >= rc.top && y < rc.top + border;
                    let bottom = y <= rc.bottom && y > rc.bottom - border;
                    if top && left { return LRESULT(HTTOPLEFT as isize); }
                    if top && right { return LRESULT(HTTOPRIGHT as isize); }
                    if bottom && left { return LRESULT(HTBOTTOMLEFT as isize); }
                    if bottom && right { return LRESULT(HTBOTTOMRIGHT as isize); }
                    if left { return LRESULT(HTLEFT as isize); }
                    if right { return LRESULT(HTRIGHT as isize); }
                    if top { return LRESULT(HTTOP as isize); }
                    if bottom { return LRESULT(HTBOTTOM as isize); }
                }
            }
            hit
        }
        _ => unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) },
    }
}

/// Converts a WinUI 3 window into a true borderless Acrylic window with no ghost caption/border.
pub fn make_window_borderless(hwnd_raw: *mut c_void, mica_alt: bool) {
    let hwnd = HWND(hwnd_raw);
    unsafe {
        let dark: BOOL = true.into();
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const BOOL).cast(),
            size_of::<BOOL>() as u32,
        );
        set_corner_preference(hwnd, IsZoomed(hwnd).as_bool());
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let backdrop: DWM_SYSTEMBACKDROP_TYPE = if mica_alt { DWMSBT_TABBEDWINDOW } else { DWMSBT_TRANSIENTWINDOW };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&backdrop as *const DWM_SYSTEMBACKDROP_TYPE).cast(),
            size_of_val(&backdrop) as u32,
        );
        let no_border: u32 = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&no_border as *const u32).cast(),
            size_of::<u32>() as u32,
        );

        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let new_style = (style
            & !((WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0) as isize))
            | WS_THICKFRAME.0 as isize;
        let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, new_style);

        let _ = SetWindowSubclass(hwnd, Some(borderless_subclass_proc), SUBCLASS_ID, 0);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DragState {
    pub hwnd: isize,
    pub start_cursor_x: i32,
    pub start_cursor_y: i32,
    pub start_win_x: i32,
    pub start_win_y: i32,
}

/// Starts a silky 120Hz Win32 timer-driven window drag with ZERO UI-tree rebuild overhead.
pub fn start_drag(hwnd_raw: *mut c_void) {
    let hwnd = HWND(hwnd_raw);
    unsafe {
        if IsZoomed(hwnd).as_bool() {
            return;
        }
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_err() {
            return;
        }
        let mut rc = RECT::default();
        if GetWindowRect(hwnd, &mut rc).is_err() {
            return;
        }
        if let Ok(mut reg) = registry().lock() {
            reg.active_drag = Some(DragState {
                hwnd: hwnd_raw as isize,
                start_cursor_x: pt.x,
                start_cursor_y: pt.y,
                start_win_x: rc.left,
                start_win_y: rc.top,
            });
        }
        let _ = SetTimer(Some(hwnd), DRAG_TIMER_ID, 8, Some(drag_timer_proc));
    }
}

pub fn minimize_window(hwnd_raw: *mut c_void) {
    unsafe { let _ = ShowWindow(HWND(hwnd_raw), SW_MINIMIZE); }
}

pub fn toggle_maximize_window(hwnd_raw: *mut c_void) -> bool {
    let hwnd = HWND(hwnd_raw);
    unsafe {
        let zoomed = IsZoomed(hwnd).as_bool();
        let _ = ShowWindow(hwnd, if zoomed { SW_RESTORE } else { SW_MAXIMIZE });
        !zoomed
    }
}

#[allow(dead_code)]
pub fn is_window_maximized(hwnd_raw: *mut c_void) -> bool {
    unsafe { IsZoomed(HWND(hwnd_raw)).as_bool() }
}

#[allow(dead_code)]
pub fn close_window_hwnd(hwnd_raw: *mut c_void) {
    unsafe { let _ = SendMessageW(HWND(hwnd_raw), WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0))); }
}

pub fn set_clipboard_text(text: &str) -> Result<(), String> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * 2;
    unsafe {
        OpenClipboard(None).map_err(|e| format!("OpenClipboard failed: {e}"))?;
        let _ = EmptyClipboard();
        let hmem: HGLOBAL = match GlobalAlloc(GLOBAL_ALLOC_FLAGS(GMEM_MOVEABLE.0), bytes) {
            Ok(h) => h,
            Err(e) => { let _ = CloseClipboard(); return Err(format!("GlobalAlloc failed: {e}")); }
        };
        let ptr = GlobalLock(hmem);
        if ptr.is_null() { let _ = CloseClipboard(); return Err("GlobalLock failed".into()); }
        std::ptr::copy_nonoverlapping(wide.as_ptr().cast::<u8>(), ptr.cast::<u8>(), bytes);
        let _ = GlobalUnlock(hmem);
        let res = SetClipboardData(CF_UNICODETEXT, Some(windows::Win32::Foundation::HANDLE(hmem.0)));
        let _ = CloseClipboard();
        res.map_err(|e| format!("SetClipboardData failed: {e}"))?;
    }
    Ok(())
}

pub fn get_clipboard_text() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let result = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
            let hmem = HGLOBAL(handle.0);
            let ptr = GlobalLock(hmem) as *const u16;
            if ptr.is_null() { return None; }
            let mut len = 0usize;
            while *ptr.add(len) != 0 { len += 1; }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(hmem);
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

pub fn pick_save_file(default_name: &str) -> Option<PathBuf> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dialog.SetOptions(FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT);
        let filters = [
            COMDLG_FILTERSPEC { pszName: windows::core::w!("Log Files (*.log;*.txt)"), pszSpec: windows::core::w!("*.log;*.txt") },
            COMDLG_FILTERSPEC { pszName: windows::core::w!("All Files (*.*)"), pszSpec: windows::core::w!("*.*") },
        ];
        let _ = dialog.SetFileTypes(&filters);
        let _ = dialog.SetDefaultExtension(&HSTRING::from("log"));
        let _ = dialog.SetFileName(&HSTRING::from(default_name));
        if dialog.Show(None).is_err() { return None; }
        let item = dialog.GetResult().ok()?;
        let path_pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = pwstr_to_string(path_pwstr);
        CoTaskMemFree(Some(path_pwstr.0.cast()));
        Some(PathBuf::from(path))
    }
}

#[allow(dead_code)]
pub fn pick_open_file() -> Option<PathBuf> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dialog.SetOptions(FOS_FORCEFILESYSTEM);
        if dialog.Show(None).is_err() { return None; }
        let item = dialog.GetResult().ok()?;
        let path_pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = pwstr_to_string(path_pwstr);
        CoTaskMemFree(Some(path_pwstr.0.cast()));
        Some(PathBuf::from(path))
    }
}

#[allow(dead_code)]
pub fn pick_folder() -> Option<PathBuf> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dialog.SetOptions(FOS_FORCEFILESYSTEM | FOS_PICKFOLDERS);
        if dialog.Show(None).is_err() { return None; }
        let item = dialog.GetResult().ok()?;
        let path_pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = pwstr_to_string(path_pwstr);
        CoTaskMemFree(Some(path_pwstr.0.cast()));
        Some(PathBuf::from(path))
    }
}

unsafe fn pwstr_to_string(pwstr: windows::core::PWSTR) -> String {
    if pwstr.is_null() { return String::new(); }
    let mut len = 0usize;
    unsafe {
        while *pwstr.0.add(len) != 0 { len += 1; }
        String::from_utf16_lossy(std::slice::from_raw_parts(pwstr.0, len))
    }
}

pub fn set_window_dark_mode(hwnd_raw: *mut c_void, dark: bool) {
    let hwnd = HWND(hwnd_raw);
    let val: BOOL = dark.into();
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&val as *const BOOL).cast(),
            size_of::<BOOL>() as u32,
        );
    }
}

pub fn detect_system_dark_mode() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("reg")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["query", r"HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize", "/v", "AppsUseLightTheme"])
        .output();
    if let Ok(output) = out {
        let s = String::from_utf8_lossy(&output.stdout);
        if s.contains("0x1") { return false; }
        if s.contains("0x0") { return true; }
    }
    true
}

#[allow(dead_code)]
fn _keep_pcwstr(_: PCWSTR) {}




