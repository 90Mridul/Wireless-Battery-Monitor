use crate::win32_raii::to_wide;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetSysColorBrush, COLOR_WINDOW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetSystemMetrics, IsWindow,
    PostMessageW, RegisterClassExW, SetForegroundWindow, ShowWindow, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOW, WA_INACTIVE, WM_ACTIVATE,
    WM_CLOSE, WM_COMMAND, WM_NCDESTROY, WNDCLASSEXW, WS_BORDER, WS_CHILD, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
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

unsafe extern "system" fn panel_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wp & 0xffff) as u32;
            let owner = OWNER.load(Ordering::Relaxed) as HWND;
            if !owner.is_null() {
                PostMessageW(owner, crate::panel_message(), id as WPARAM, 0);
            }
            DestroyWindow(h);
            0
        }
        WM_ACTIVATE if (wp & 0xffff) as u32 == WA_INACTIVE => {
            DestroyWindow(h);
            0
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

pub fn show(host: HWND, inst: HINSTANCE, rows: &[(String, String, bool)], startup: bool) {
    let old = PANEL.load(Ordering::Relaxed) as HWND;
    if !old.is_null() && unsafe { IsWindow(old) } != 0 {
        unsafe { DestroyWindow(old) };
        return;
    }
    let class = to_wide("WirelessBatteryMiniPanel");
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
    let width = 390;
    let visible_rows = rows.len().min(10);
    let height = 112 + visible_rows as i32 * 38 + if rows.len() > visible_rows { 22 } else { 0 };
    let mut pt = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut pt);
    }
    let screen_x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let screen_y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let screen_w = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let screen_h = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    let x = (pt.x - width / 2).clamp(
        screen_x + 4,
        (screen_x + screen_w - width - 4).max(screen_x + 4),
    );
    let y = (pt.y - height - 12).clamp(
        screen_y + 4,
        (screen_y + screen_h - height - 4).max(screen_y + 4),
    );
    OWNER.store(host as isize, Ordering::Relaxed);
    let panel = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_BORDER,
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
    if panel.is_null() {
        return;
    }
    PANEL.store(panel as isize, Ordering::Relaxed);
    child(
        panel,
        inst,
        "STATIC",
        "WIRELESS BATTERY MONITOR",
        0,
        16,
        12,
        350,
        24,
    );
    child(
        panel,
        inst,
        "STATIC",
        "Your devices at a glance",
        0,
        16,
        35,
        350,
        22,
    );
    if rows.is_empty() {
        child(
            panel,
            inst,
            "STATIC",
            "No devices detected yet. Use Refresh to scan again.",
            0,
            16,
            68,
            356,
            38,
        );
    } else {
        for (idx, (name, level, visible)) in rows.iter().take(visible_rows).enumerate() {
            let y = 66 + idx as i32 * 38;
            let label = format!("{}   {}", name, level);
            child(panel, inst, "STATIC", &label, 0, 16, y + 5, 225, 26);
            child(
                panel,
                inst,
                "BUTTON",
                "History",
                ACTION_HISTORY_BASE + idx as u32,
                245,
                y,
                64,
                28,
            );
            child(
                panel,
                inst,
                "BUTTON",
                if *visible { "Hide" } else { "Show" },
                ACTION_HIDE_BASE + idx as u32,
                315,
                y,
                58,
                28,
            );
        }
    }
    if rows.len() > visible_rows {
        child(
            panel,
            inst,
            "STATIC",
            &format!("…and {} more devices", rows.len() - visible_rows),
            0,
            16,
            66 + visible_rows as i32 * 38,
            300,
            20,
        );
    }
    let footer = height - 38;
    child(
        panel,
        inst,
        "BUTTON",
        "Refresh",
        ACTION_REFRESH,
        16,
        footer,
        64,
        26,
    );
    child(
        panel,
        inst,
        "BUTTON",
        "Widget",
        ACTION_WIDGET,
        86,
        footer,
        58,
        26,
    );
    child(
        panel,
        inst,
        "BUTTON",
        "Tray",
        ACTION_TRAY,
        150,
        footer,
        48,
        26,
    );
    child(
        panel,
        inst,
        "BUTTON",
        if startup {
            "Startup: On"
        } else {
            "Startup: Off"
        },
        ACTION_STARTUP,
        204,
        footer,
        88,
        26,
    );
    child(
        panel,
        inst,
        "BUTTON",
        "Exit",
        ACTION_EXIT,
        298,
        footer,
        75,
        26,
    );
    unsafe {
        ShowWindow(panel, SW_SHOW);
        SetForegroundWindow(panel);
    }
}
