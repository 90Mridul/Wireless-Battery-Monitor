use crate::win32_raii::to_wide;
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetSysColorBrush, SetBkMode, SetTextColor, COLOR_WINDOW, TRANSPARENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetDlgItem, GetSystemMetrics, IsIconic,
    IsWindow, PostMessageW, RegisterClassExW, SetForegroundWindow, SetWindowTextW, ShowWindow,
    SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_RESTORE, SW_SHOW, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLORSTATIC, WM_NCDESTROY, WNDCLASSEXW, WS_CHILD, WS_EX_APPWINDOW, WS_OVERLAPPEDWINDOW,
    WS_VISIBLE,
};

pub const ACTION_REFRESH: u32 = 1;
pub const ACTION_WIDGET: u32 = 2;
pub const ACTION_TRAY: u32 = 3;
pub const ACTION_STARTUP: u32 = 4;
pub const ACTION_EXIT: u32 = 5;
pub const ACTION_HISTORY_BASE: u32 = 1000;
pub const ACTION_HIDE_BASE: u32 = 2000;

static OWNER: AtomicIsize = AtomicIsize::new(0);
static PANEL: AtomicIsize = AtomicIsize::new(0);
const ROW_LABEL_BASE: u32 = 3100;
const EMPTY_LABEL: u32 = 3000;
const MORE_LABEL: u32 = 3001;
static VISIBLE_ROWS: AtomicUsize = AtomicUsize::new(10);
static LABEL_CHARS: AtomicUsize = AtomicUsize::new(30);

unsafe extern "system" fn panel_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wp & 0xffff) as u32;
            let owner = OWNER.load(Ordering::Relaxed) as HWND;
            if !owner.is_null() {
                PostMessageW(owner, crate::panel_message(), id as WPARAM, 0);
            }
            0
        }
        WM_CTLCOLORSTATIC => {
            SetBkMode(wp as _, TRANSPARENT as i32);
            SetTextColor(wp as _, 0x00201A16);
            GetSysColorBrush(COLOR_WINDOW) as LRESULT
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_NCDESTROY => {
            PANEL.store(0, Ordering::Relaxed);
            DefWindowProcW(h, msg, wp, lp)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

fn child(
    parent: HWND,
    inst: HINSTANCE,
    class: &str,
    text: &str,
    id: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) {
    let c = to_wide(class);
    let t = to_wide(text);
    unsafe {
        CreateWindowExW(
            0,
            c.as_ptr(),
            t.as_ptr(),
            WS_CHILD | WS_VISIBLE,
            x,
            y,
            w,
            h,
            parent,
            id as isize as _,
            inst,
            std::ptr::null(),
        );
    }
}

pub fn update(rows: &[(String, String, bool)], startup: bool) {
    let window = PANEL.load(Ordering::Relaxed) as HWND;
    if window.is_null() || unsafe { IsWindow(window) } == 0 {
        return;
    }
    let visible_rows = VISIBLE_ROWS.load(Ordering::Relaxed).min(10);
    for idx in 0..10usize {
        let name_id = ROW_LABEL_BASE + idx as u32;
        let history_id = ACTION_HISTORY_BASE + idx as u32;
        let hide_id = ACTION_HIDE_BASE + idx as u32;
        let name_hwnd = unsafe { GetDlgItem(window, name_id as i32) };
        let history_hwnd = unsafe { GetDlgItem(window, history_id as i32) };
        let hide_hwnd = unsafe { GetDlgItem(window, hide_id as i32) };
        if idx < visible_rows {
            if let Some((name, level, visible)) = rows.get(idx) {
                let max_name_chars = LABEL_CHARS
                    .load(Ordering::Relaxed)
                    .saturating_sub(10)
                    .max(8);
                let short_name: String = name.chars().take(max_name_chars).collect();
                let label = to_wide(&format!("{short_name}    {level}"));
                let hide = to_wide(if *visible { "Hide" } else { "Show" });
                unsafe {
                    SetWindowTextW(name_hwnd, label.as_ptr());
                    SetWindowTextW(hide_hwnd, hide.as_ptr());
                    ShowWindow(name_hwnd, SW_SHOW);
                    ShowWindow(history_hwnd, SW_SHOW);
                    ShowWindow(hide_hwnd, SW_SHOW);
                }
            } else {
                unsafe {
                    ShowWindow(name_hwnd, SW_HIDE);
                    ShowWindow(history_hwnd, SW_HIDE);
                    ShowWindow(hide_hwnd, SW_HIDE);
                }
            }
        } else {
            unsafe {
                ShowWindow(name_hwnd, SW_HIDE);
                ShowWindow(history_hwnd, SW_HIDE);
                ShowWindow(hide_hwnd, SW_HIDE);
            }
        }
    }
    let empty = unsafe { GetDlgItem(window, EMPTY_LABEL as i32) };
    let more = unsafe { GetDlgItem(window, MORE_LABEL as i32) };
    if rows.is_empty() {
        unsafe {
            ShowWindow(empty, SW_SHOW);
            ShowWindow(more, SW_HIDE);
        }
    } else {
        unsafe {
            ShowWindow(empty, SW_HIDE);
        }
        if rows.len() > visible_rows {
            let text = to_wide(&format!("And {} more devices", rows.len() - visible_rows));
            unsafe {
                SetWindowTextW(more, text.as_ptr());
                ShowWindow(more, SW_SHOW);
            }
        } else {
            unsafe {
                ShowWindow(more, SW_HIDE);
            }
        }
    }
    let startup_text = to_wide(if startup { "Auto: On" } else { "Auto: Off" });
    let startup_button = unsafe { GetDlgItem(window, ACTION_STARTUP as i32) };
    unsafe {
        SetWindowTextW(startup_button, startup_text.as_ptr());
    }
}

pub fn show(host: HWND, inst: HINSTANCE, rows: &[(String, String, bool)], startup: bool) {
    let old = PANEL.load(Ordering::Relaxed) as HWND;
    if !old.is_null() && unsafe { IsWindow(old) } != 0 {
        unsafe {
            if IsIconic(old) != 0 {
                ShowWindow(old, SW_RESTORE);
            }
            SetForegroundWindow(old);
        }
        return;
    }
    let class = to_wide("WirelessBatteryMainWindow");
    let title = to_wide("Wireless Battery Monitor");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(panel_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: inst,
        hIcon: std::ptr::null_mut(),
        hCursor: std::ptr::null_mut(),
        hbrBackground: unsafe { GetSysColorBrush(COLOR_WINDOW) },
        lpszMenuName: std::ptr::null(),
        lpszClassName: class.as_ptr(),
        hIconSm: std::ptr::null_mut(),
    };
    unsafe {
        RegisterClassExW(&wc);
    }
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let width = screen_w.saturating_sub(32).clamp(360, 660);
    let visible_rows = rows
        .len()
        .min(10)
        .min(((screen_h - 220) / 42).max(1) as usize);
    let count = visible_rows.max(1) as i32;
    let height = (205 + count * 42).min((screen_h - 32).max(220));
    VISIBLE_ROWS.store(visible_rows.max(1), Ordering::Relaxed);
    let x = ((screen_w - width) / 2).max(0);
    let y = ((screen_h - height) / 2).max(0);
    OWNER.store(host as isize, Ordering::Relaxed);
    let window = unsafe {
        CreateWindowExW(
            WS_EX_APPWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            x,
            y,
            width,
            height,
            host,
            std::ptr::null_mut(),
            inst,
            std::ptr::null(),
        )
    };
    if window.is_null() {
        return;
    }
    PANEL.store(window as isize, Ordering::Relaxed);
    child(
        window,
        inst,
        "STATIC",
        "Connected devices",
        0,
        20,
        18,
        400,
        28,
    );
    child(
        window,
        inst,
        "STATIC",
        "Battery levels update automatically",
        0,
        20,
        46,
        400,
        24,
    );
    child(
        window,
        inst,
        "STATIC",
        "No devices detected. Select Refresh to scan again.",
        EMPTY_LABEL,
        20,
        82,
        600,
        36,
    );
    child(
        window,
        inst,
        "STATIC",
        "",
        MORE_LABEL,
        20,
        82 + count * 42,
        600,
        24,
    );
    let history_x = width - 190;
    let hide_x = width - 100;
    LABEL_CHARS.store(((history_x - 30) / 8).max(8) as usize, Ordering::Relaxed);
    for idx in 0..10usize {
        let row_y = 82 + idx as i32 * 42;
        child(
            window,
            inst,
            "STATIC",
            "",
            ROW_LABEL_BASE + idx as u32,
            20,
            row_y,
            history_x - 30,
            32,
        );
        child(
            window,
            inst,
            "BUTTON",
            "History",
            ACTION_HISTORY_BASE + idx as u32,
            history_x,
            row_y,
            82,
            30,
        );
        child(
            window,
            inst,
            "BUTTON",
            "Hide",
            ACTION_HIDE_BASE + idx as u32,
            hide_x,
            row_y,
            82,
            30,
        );
    }
    let footer = height - 68;
    let button_width = (width - 56) / 5;
    for (index, (text, action)) in [
        ("Refresh", ACTION_REFRESH),
        ("Widget", ACTION_WIDGET),
        ("Tray", ACTION_TRAY),
        (
            if startup { "Auto: On" } else { "Auto: Off" },
            ACTION_STARTUP,
        ),
        ("Exit", ACTION_EXIT),
    ]
    .iter()
    .enumerate()
    {
        child(
            window,
            inst,
            "BUTTON",
            text,
            *action,
            20 + index as i32 * (button_width + 4),
            footer,
            button_width,
            30,
        );
    }
    PANEL.store(window as isize, Ordering::Relaxed);
    update(rows, startup);
    unsafe {
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
    }
}
