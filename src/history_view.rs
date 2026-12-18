use crate::{history, win32_raii::to_wide};
use std::{
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreatePen, DeleteObject, EndPaint, FillRect, GetSysColorBrush, InvalidateRect,
    LineTo, MoveToEx, SelectObject, SetBkMode, SetTextColor, TextOutW, COLOR_WINDOW, PS_SOLID,
    TRANSPARENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetCursorPos, GetSystemMetrics,
    RegisterClassExW, SetForegroundWindow, ShowWindow, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_CLOSE, WM_COMMAND,
    WM_NCDESTROY, WM_PAINT, WNDCLASSEXW, WS_BORDER, WS_CHILD, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP, WS_VISIBLE,
};

const CLASS: &str = "WirelessBatteryHistoryGraph";
const RANGE_24H: usize = 1;
const RANGE_7D: usize = 2;
const RANGE_30D: usize = 3;
const DAY: u64 = 86_400;

struct ViewState {
    key: String,
    name: String,
    range: u64,
}

static VIEW: Mutex<Option<ViewState>> = Mutex::new(None);

fn label(dc: windows_sys::Win32::Graphics::Gdi::HDC, x: i32, y: i32, text: &str, color: u32) {
    let text = to_wide(text);
    unsafe {
        SetTextColor(dc, color);
        TextOutW(dc, x, y, text.as_ptr(), text.len().saturating_sub(1) as i32);
    }
}

unsafe extern "system" fn graph_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let range = match wp & 0xffff {
                RANGE_24H => DAY,
                RANGE_7D => DAY * 7,
                RANGE_30D => DAY * 30,
                _ => return 0,
            };
            if let Ok(mut view) = VIEW.lock() {
                if let Some(view) = view.as_mut() {
                    view.range = range;
                }
            }
            InvalidateRect(h, std::ptr::null(), 1);
            0
        }
        WM_PAINT => {
            let mut ps = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            let mut client: RECT = std::mem::zeroed();
            GetClientRect(h, &mut client);
            FillRect(dc, &client, GetSysColorBrush(COLOR_WINDOW));
            SetBkMode(dc, TRANSPARENT as i32);

            let snapshot = VIEW
                .lock()
                .ok()
                .and_then(|v| v.as_ref().map(|v| (v.key.clone(), v.name.clone(), v.range)));
            if let Some((key, name, span)) = snapshot {
                let points = history::points(&key, span);
                let range_label = match span {
                    x if x == DAY => "Last 24 hours",
                    x if x == DAY * 7 => "Last 7 days",
                    _ => "Last 30 days",
                };
                let title: String = name.chars().take(22).collect();
                label(dc, 24, 16, &title, 0x00201A16);
                label(dc, 24, 40, range_label, 0x00776A60);
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();

                let left = 62;
                let right = (client.right - 24).max(left + 40);
                let top = 88;
                let bottom = (client.bottom - 62).max(top + 40);
                let grid = CreatePen(PS_SOLID, 1, 0x00E8E2DC);
                let old = SelectObject(dc, grid);
                for percent in [0, 25, 50, 75, 100] {
                    let y = bottom - (bottom - top) * percent / 100;
                    MoveToEx(dc, left, y, std::ptr::null_mut());
                    LineTo(dc, right, y);
                    label(dc, 20, y - 8, &format!("{percent}%"), 0x00776A60);
                }
                label(
                    dc,
                    left,
                    bottom + 16,
                    &format!("{} ago", range_label.trim_start_matches("Last ")),
                    0x00776A60,
                );
                label(dc, right - 24, bottom + 16, "Now", 0x00776A60);
                SelectObject(dc, old);
                DeleteObject(grid);

                if points.is_empty() {
                    label(
                        dc,
                        left + 20,
                        top + 40,
                        "No readings in this range yet",
                        0x00776A60,
                    );
                } else {
                    let start = now.saturating_sub(span);
                    let line = CreatePen(PS_SOLID, 3, 0x00D17A24);
                    let old = SelectObject(dc, line);
                    for (idx, (time, percent)) in points.iter().enumerate() {
                        let elapsed = time.saturating_sub(start).min(span);
                        let x = left + ((right - left) as u64 * elapsed / span.max(1)) as i32;
                        let y = bottom - (bottom - top) * percent / 100;
                        if idx == 0 {
                            MoveToEx(dc, x, y, std::ptr::null_mut());
                        } else {
                            LineTo(dc, x, y);
                        }
                    }
                    SelectObject(dc, old);
                    DeleteObject(line);
                    if let Some((_, percent)) = points.last() {
                        label(
                            dc,
                            left,
                            62,
                            &format!("Latest: {percent}% | {} readings", points.len()),
                            0x004D4038,
                        );
                    }
                }
            }
            EndPaint(h, &ps);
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
            if let Ok(mut view) = VIEW.lock() {
                *view = None;
            }
            DefWindowProcW(h, msg, wp, lp)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

fn button(parent: HWND, inst: HINSTANCE, text: &str, id: usize, x: i32) {
    let class = to_wide("BUTTON");
    let text = to_wide(text);
    unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            text.as_ptr(),
            WS_CHILD | WS_VISIBLE,
            x,
            10,
            82,
            28,
            parent,
            id as _,
            inst,
            std::ptr::null(),
        );
    }
}

pub fn show(owner: HWND, inst: HINSTANCE, key: &str, name: &str) {
    if let Ok(mut view) = VIEW.lock() {
        *view = Some(ViewState {
            key: key.to_string(),
            name: name.to_string(),
            range: DAY,
        });
    }
    let class = to_wide(CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(graph_proc),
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
    let (width, height) = (480, 330);
    let mut point = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut point);
    }
    let sx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let sy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let sw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let sh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    let x = (point.x - width / 2).clamp(sx + 4, (sx + sw - width - 4).max(sx + 4));
    let y = (point.y - height - 12).clamp(sy + 4, (sy + sh - height - 4).max(sy + 4));
    let title = to_wide("Battery History");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_BORDER,
            x,
            y,
            width,
            height,
            owner,
            std::ptr::null_mut(),
            inst,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return;
    }
    button(hwnd, inst, "24 hours", RANGE_24H, 204);
    button(hwnd, inst, "7 days", RANGE_7D, 292);
    button(hwnd, inst, "30 days", RANGE_30D, 380);
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
}
