use crate::{history, win32_raii::to_wide};
use std::{
    sync::{
        atomic::{AtomicIsize, Ordering},
        Mutex,
    },
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, Ellipse,
    EndPaint, FillRect, GetSysColorBrush, InvalidateRect, MoveToEx, RoundRect, SelectObject,
    SetBkMode, SetTextColor, COLOR_WINDOW, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER,
    FW_BOLD, FW_NORMAL, PS_SOLID, TRANSPARENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetSystemMetrics, IsIconic,
    IsWindow, RegisterClassExW, SetForegroundWindow, ShowWindow, SM_CXSCREEN, SM_CYSCREEN,
    SW_RESTORE, SW_SHOW, WM_CLOSE, WM_ERASEBKGND, WM_LBUTTONUP, WM_NCDESTROY, WM_PAINT,
    WNDCLASSEXW, WS_EX_APPWINDOW, WS_OVERLAPPEDWINDOW,
};

const CLASS: &str = "WirelessBatteryHistoryGraph";
const DAY: u64 = 86_400;
const RANGE_BUTTONS: [(usize, u64, &str); 3] = [
    (1, DAY, "24 hours"),
    (2, DAY * 7, "7 days"),
    (3, DAY * 30, "30 days"),
];

struct ViewState {
    key: String,
    name: String,
    range: u64,
}

static VIEW: Mutex<Option<ViewState>> = Mutex::new(None);
static GRAPH_WINDOW: AtomicIsize = AtomicIsize::new(0);

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | ((g as u32) << 8) | ((b as u32) << 16)
}

unsafe fn rounded(dc: windows_sys::Win32::Graphics::Gdi::HDC, r: RECT, fill: u32, edge: u32) {
    let brush = CreateSolidBrush(fill);
    let pen = CreatePen(PS_SOLID, 1, edge);
    let old_brush = SelectObject(dc, brush as _);
    let old_pen = SelectObject(dc, pen as _);
    RoundRect(dc, r.left, r.top, r.right, r.bottom, 12, 12);
    SelectObject(dc, old_brush);
    SelectObject(dc, old_pen);
    DeleteObject(brush as _);
    DeleteObject(pen as _);
}

unsafe fn text(
    dc: windows_sys::Win32::Graphics::Gdi::HDC,
    font: windows_sys::Win32::Graphics::Gdi::HFONT,
    color: u32,
    r: RECT,
    value: &str,
) {
    let wide = to_wide(value);
    let old_font = SelectObject(dc, font as _);
    SetTextColor(dc, color);
    let mut rect = r;
    DrawTextW(
        dc,
        wide.as_ptr(),
        wide.len().saturating_sub(1) as i32,
        &mut rect,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    SelectObject(dc, old_font);
}

unsafe fn paint(h: HWND) {
    let mut ps = std::mem::zeroed();
    let dc = BeginPaint(h, &mut ps);
    let mut client: RECT = std::mem::zeroed();
    GetClientRect(h, &mut client);
    let bg = CreateSolidBrush(rgb(244, 247, 251));
    FillRect(dc, &client, bg);
    DeleteObject(bg as _);
    SetBkMode(dc, TRANSPARENT as i32);

    let snapshot = VIEW
        .lock()
        .ok()
        .and_then(|v| v.as_ref().map(|v| (v.key.clone(), v.name.clone(), v.range)));
    let Some((key, name, span)) = snapshot else {
        EndPaint(h, &ps);
        return;
    };
    let header = RECT {
        left: 0,
        top: 0,
        right: client.right,
        bottom: 96,
    };
    let header_brush = CreateSolidBrush(rgb(22, 36, 58));
    FillRect(dc, &header, header_brush);
    DeleteObject(header_brush as _);

    let face = to_wide("Segoe UI");
    let title_font = CreateFontW(
        22,
        0,
        0,
        0,
        FW_BOLD as i32,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        face.as_ptr(),
    );
    let body_font = CreateFontW(
        14,
        0,
        0,
        0,
        FW_NORMAL as i32,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        face.as_ptr(),
    );
    let strong_font = CreateFontW(
        15,
        0,
        0,
        0,
        FW_BOLD as i32,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        face.as_ptr(),
    );
    let small_font = CreateFontW(
        12,
        0,
        0,
        0,
        FW_NORMAL as i32,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        face.as_ptr(),
    );

    let title: String = name.chars().take(28).collect();
    text(
        dc,
        title_font,
        rgb(255, 255, 255),
        RECT {
            left: 24,
            top: 10,
            right: client.right - 24,
            bottom: 40,
        },
        &title,
    );
    text(
        dc,
        body_font,
        rgb(197, 211, 229),
        RECT {
            left: 24,
            top: 37,
            right: client.right - 24,
            bottom: 58,
        },
        "Battery history  |  Local readings from your device",
    );

    for (idx, (_, range, caption)) in RANGE_BUTTONS.iter().enumerate() {
        let left = 24 + idx as i32 * 92;
        let r = RECT {
            left,
            top: 64,
            right: left + 84,
            bottom: 90,
        };
        let selected = *range == span;
        let fill = if selected {
            rgb(53, 126, 216)
        } else {
            rgb(41, 58, 82)
        };
        rounded(dc, r, fill, fill);
        text(dc, small_font, rgb(255, 255, 255), r, caption);
    }

    let card = RECT {
        left: 20,
        top: 110,
        right: client.right - 20,
        bottom: client.bottom - 18,
    };
    rounded(dc, card, rgb(255, 255, 255), rgb(225, 232, 240));
    let points = history::points(&key, span);
    let range_name = match span {
        x if x == DAY => "Last 24 hours",
        x if x == DAY * 7 => "Last 7 days",
        _ => "Last 30 days",
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let left = card.left + 58;
    let right = (card.right - 24).max(left + 30);
    let top = card.top + 66;
    let bottom = (card.bottom - 46).max(top + 24);
    if points.is_empty() {
        text(
            dc,
            strong_font,
            rgb(77, 94, 115),
            RECT {
                left: card.left + 24,
                top: card.top + 18,
                right: card.right - 24,
                bottom: card.top + 46,
            },
            "No battery readings in this range yet",
        );
        text(
            dc,
            body_font,
            rgb(117, 132, 150),
            RECT {
                left: card.left + 24,
                top: card.top + 48,
                right: card.right - 24,
                bottom: card.top + 76,
            },
            "Keep the app running to build a history for this device.",
        );
    } else {
        let (latest_time, latest) = points[points.len() - 1];
        let first = points.iter().map(|p| p.1).min().unwrap_or(latest);
        let high = points.iter().map(|p| p.1).max().unwrap_or(latest);
        let summary = format!(
            "Latest  {latest}%     Range  {first}% - {high}%     {} readings",
            points.len()
        );
        text(
            dc,
            strong_font,
            rgb(37, 54, 75),
            RECT {
                left: card.left + 24,
                top: card.top + 14,
                right: card.right - 24,
                bottom: card.top + 42,
            },
            &summary,
        );

        let grid = CreatePen(PS_SOLID, 1, rgb(231, 236, 242));
        let old = SelectObject(dc, grid as _);
        for pct in [0, 25, 50, 75, 100] {
            let y = bottom - (bottom - top) * pct / 100;
            MoveToEx(dc, left, y, std::ptr::null_mut());
            windows_sys::Win32::Graphics::Gdi::LineTo(dc, right, y);
            text(
                dc,
                small_font,
                rgb(117, 132, 150),
                RECT {
                    left: card.left + 10,
                    top: y - 9,
                    right: left - 10,
                    bottom: y + 9,
                },
                &format!("{pct}%"),
            );
        }
        SelectObject(dc, old);
        DeleteObject(grid as _);

        let start = now.saturating_sub(span);
        let line = CreatePen(PS_SOLID, 3, rgb(49, 126, 219));
        let old = SelectObject(dc, line as _);
        let stride = (points.len() / 2400).max(1);
        let mut last_xy = (left, bottom);
        for (idx, (time, pct)) in points.iter().step_by(stride).enumerate() {
            let elapsed = time.saturating_sub(start).min(span);
            let x = left + ((right - left) as u64 * elapsed / span.max(1)) as i32;
            let y = bottom - (bottom - top) * pct / 100;
            if idx == 0 {
                MoveToEx(dc, x, y, std::ptr::null_mut());
            } else {
                windows_sys::Win32::Graphics::Gdi::LineTo(dc, x, y);
            }
            last_xy = (x, y);
        }
        let last_x = left
            + ((right - left) as u64 * latest_time.saturating_sub(start).min(span) / span.max(1))
                as i32;
        let last_y = bottom - (bottom - top) * latest / 100;
        if last_xy.0 != last_x || last_xy.1 != last_y {
            MoveToEx(dc, last_xy.0, last_xy.1, std::ptr::null_mut());
            windows_sys::Win32::Graphics::Gdi::LineTo(dc, last_x, last_y);
        }
        SelectObject(dc, old);
        DeleteObject(line as _);
        let marker = CreateSolidBrush(rgb(49, 126, 219));
        let outline = CreatePen(PS_SOLID, 2, rgb(255, 255, 255));
        let old_brush = SelectObject(dc, marker as _);
        let old_pen = SelectObject(dc, outline as _);
        Ellipse(dc, last_x - 6, last_y - 6, last_x + 6, last_y + 6);
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        DeleteObject(marker as _);
        DeleteObject(outline as _);

        text(
            dc,
            small_font,
            rgb(117, 132, 150),
            RECT {
                left,
                top: bottom + 12,
                right: left + 150,
                bottom: bottom + 32,
            },
            &format!("{} ago", range_name.trim_start_matches("Last ")),
        );
        text(
            dc,
            small_font,
            rgb(117, 132, 150),
            RECT {
                left: right - 44,
                top: bottom + 12,
                right,
                bottom: bottom + 32,
            },
            "Now",
        );
    }

    DeleteObject(title_font as _);
    DeleteObject(body_font as _);
    DeleteObject(strong_font as _);
    DeleteObject(small_font as _);
    EndPaint(h, &ps);
}

unsafe extern "system" fn graph_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(h);
            0
        }
        WM_ERASEBKGND => 1,
        WM_LBUTTONUP => {
            let x = (lp as u16 as i16) as i32;
            let y = ((lp >> 16) as u16 as i16) as i32;
            if (64..90).contains(&y) {
                let idx = ((x - 24) / 92) as usize;
                if let Some((_, range, _)) = RANGE_BUTTONS
                    .get(idx)
                    .filter(|_| x >= 24 + idx as i32 * 92 && x < 108 + idx as i32 * 92)
                {
                    if let Ok(mut view) = VIEW.lock() {
                        if let Some(view) = view.as_mut() {
                            view.range = *range;
                        }
                    }
                    InvalidateRect(h, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_NCDESTROY => {
            GRAPH_WINDOW.store(0, Ordering::Relaxed);
            if let Ok(mut view) = VIEW.lock() {
                *view = None;
            }
            DefWindowProcW(h, msg, wp, lp)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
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
    let old = GRAPH_WINDOW.load(Ordering::Relaxed) as HWND;
    if !old.is_null() && unsafe { IsWindow(old) } != 0 {
        unsafe {
            InvalidateRect(old, std::ptr::null(), 0);
            if IsIconic(old) != 0 {
                ShowWindow(old, SW_RESTORE);
            }
            SetForegroundWindow(old);
        }
        return;
    }
    let class = to_wide(CLASS);
    let title = to_wide("Battery History");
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
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let width = screen_w.saturating_sub(32).clamp(420, 760);
    let height = (screen_h - 32).clamp(300, 560);
    let x = ((screen_w - width) / 2).max(0);
    let y = ((screen_h - height) / 2).max(0);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_APPWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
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
    GRAPH_WINDOW.store(hwnd as isize, Ordering::Relaxed);
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
}
