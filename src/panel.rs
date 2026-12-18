use crate::win32_raii::to_wide;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, GetSysColorBrush, InvalidateRect, RoundRect, SelectObject, SetBkMode, SetTextColor,
    COLOR_WINDOW, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, FW_BOLD, FW_NORMAL,
    PS_SOLID, TRANSPARENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetSystemMetrics, IsIconic,
    IsWindow, PostMessageW, RegisterClassExW, SetForegroundWindow, ShowWindow, SM_CXSCREEN,
    SM_CYSCREEN, SW_RESTORE, SW_SHOW, WM_CLOSE, WM_ERASEBKGND, WM_LBUTTONUP, WM_MOUSEWHEEL,
    WM_NCDESTROY, WM_PAINT, WNDCLASSEXW, WS_EX_APPWINDOW, WS_OVERLAPPEDWINDOW,
};

pub const ACTION_REFRESH: u32 = 1;
pub const ACTION_WIDGET: u32 = 2;
pub const ACTION_TRAY: u32 = 3;
pub const ACTION_STARTUP: u32 = 4;
pub const ACTION_EXIT: u32 = 5;
pub const ACTION_HISTORY_BASE: u32 = 1000;
pub const ACTION_HIDE_BASE: u32 = 2000;

const CLASS: &str = "WirelessBatteryMainWindow";
const MAX_ROWS: usize = 10;
const HEADER_HEIGHT: i32 = 88;
const ROW_TOP: i32 = 102;
const ROW_HEIGHT: i32 = 66;
const ROW_GAP: i32 = 10;
const FOOTER_HEIGHT: i32 = 48;

#[derive(Clone)]
pub struct DeviceRow {
    pub name: String,
    pub level: String,
    pub percent: i32,
    pub charging: bool,
    pub low: bool,
    pub visible: bool,
}

#[derive(Clone)]
struct PanelData {
    rows: Vec<DeviceRow>,
    startup: bool,
    visible_rows: usize,
    scroll: usize,
}

static OWNER: AtomicIsize = AtomicIsize::new(0);
static PANEL: AtomicIsize = AtomicIsize::new(0);
static DATA: Mutex<Option<PanelData>> = Mutex::new(None);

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

fn button_rects(width: i32, footer_y: i32) -> [(u32, RECT); 5] {
    let gap = 8;
    let button_width = ((width - 40 - gap * 4) / 5).max(52);
    let labels = [
        ACTION_REFRESH,
        ACTION_WIDGET,
        ACTION_TRAY,
        ACTION_STARTUP,
        ACTION_EXIT,
    ];
    std::array::from_fn(|i| {
        let left = 20 + i as i32 * (button_width + gap);
        (
            labels[i],
            RECT {
                left,
                top: footer_y,
                right: left + button_width,
                bottom: footer_y + 32,
            },
        )
    })
}

fn row_rect(width: i32, index: usize) -> RECT {
    let top = ROW_TOP + index as i32 * (ROW_HEIGHT + ROW_GAP);
    RECT {
        left: 20,
        top,
        right: width - 20,
        bottom: top + ROW_HEIGHT,
    }
}

fn contains(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn click_action(x: i32, y: i32, width: i32, height: i32, data: &PanelData) -> Option<u32> {
    for visible_idx in 0..data
        .visible_rows
        .min(data.rows.len().saturating_sub(data.scroll))
    {
        let idx = data.scroll + visible_idx;
        let row = row_rect(width, visible_idx);
        let hide = RECT {
            left: row.right - 82,
            top: row.top + 18,
            right: row.right - 12,
            bottom: row.top + 50,
        };
        let history = RECT {
            left: row.right - 164,
            top: row.top + 18,
            right: row.right - 92,
            bottom: row.top + 50,
        };
        if contains(history, x, y) {
            return Some(ACTION_HISTORY_BASE + idx as u32);
        }
        if contains(hide, x, y) {
            return Some(ACTION_HIDE_BASE + idx as u32);
        }
    }
    button_rects(width, height - FOOTER_HEIGHT)
        .into_iter()
        .find_map(|(id, rect)| contains(rect, x, y).then_some(id))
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

    let data = DATA.lock().ok().and_then(|d| d.clone());
    let Some(data) = data else {
        EndPaint(h, &ps);
        return;
    };
    let width = client.right;
    let header = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: HEADER_HEIGHT,
    };
    let header_brush = CreateSolidBrush(rgb(22, 36, 58));
    FillRect(dc, &header, header_brush);
    DeleteObject(header_brush as _);

    let face = to_wide("Segoe UI");
    let title_font = CreateFontW(
        23,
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
        16,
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
    let normal_font = CreateFontW(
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

    text(
        dc,
        title_font,
        rgb(255, 255, 255),
        RECT {
            left: 24,
            top: 14,
            right: width - 24,
            bottom: 46,
        },
        "Wireless Battery Monitor",
    );
    let shown = data.rows.iter().filter(|r| r.visible).count();
    let summary = if data.rows.len() > data.visible_rows {
        format!(
            "{} devices  |  {shown} shown  |  Scroll to browse",
            data.rows.len()
        )
    } else {
        format!(
            "{} devices  |  {shown} shown  |  Battery levels and history",
            data.rows.len()
        )
    };
    text(
        dc,
        normal_font,
        rgb(197, 211, 229),
        RECT {
            left: 26,
            top: 49,
            right: width - 24,
            bottom: 76,
        },
        &summary,
    );

    for (idx, row) in data
        .rows
        .iter()
        .skip(data.scroll)
        .take(data.visible_rows)
        .enumerate()
    {
        let card = row_rect(width, idx);
        rounded(dc, card, rgb(255, 255, 255), rgb(226, 232, 240));
        let action_left = card.right - 174;
        let name_right = action_left - 12;
        let name_color = if row.visible {
            rgb(31, 45, 61)
        } else {
            rgb(130, 142, 156)
        };
        text(
            dc,
            body_font,
            name_color,
            RECT {
                left: card.left + 14,
                top: card.top + 7,
                right: name_right,
                bottom: card.top + 30,
            },
            &row.name,
        );
        let level = if row.charging {
            format!("{}  |  Charging", row.level)
        } else {
            row.level.clone()
        };
        let level_color = if row.low {
            rgb(194, 55, 55)
        } else {
            rgb(103, 119, 139)
        };
        text(
            dc,
            small_font,
            level_color,
            RECT {
                left: card.left + 14,
                top: card.top + 34,
                right: name_right,
                bottom: card.top + 55,
            },
            &level,
        );

        let track = RECT {
            left: card.left + 14,
            top: card.bottom - 9,
            right: action_left - 12,
            bottom: card.bottom - 4,
        };
        rounded(dc, track, rgb(231, 237, 244), rgb(231, 237, 244));
        if (0..=100).contains(&row.percent) {
            let fill_width = (track.right - track.left) * row.percent / 100;
            if fill_width > 0 {
                let color = if row.low {
                    rgb(218, 72, 72)
                } else if row.charging {
                    rgb(28, 157, 125)
                } else {
                    rgb(52, 127, 219)
                };
                let fill = RECT {
                    right: track.left + fill_width,
                    ..track
                };
                rounded(dc, fill, color, color);
            }
        }

        let history = RECT {
            left: card.right - 164,
            top: card.top + 18,
            right: card.right - 92,
            bottom: card.top + 50,
        };
        rounded(dc, history, rgb(232, 241, 252), rgb(216, 230, 247));
        text(dc, normal_font, rgb(39, 105, 183), history, "History");
        let hide = RECT {
            left: card.right - 82,
            top: card.top + 18,
            right: card.right - 12,
            bottom: card.top + 50,
        };
        rounded(dc, hide, rgb(246, 248, 251), rgb(226, 232, 240));
        text(
            dc,
            normal_font,
            rgb(82, 96, 114),
            hide,
            if row.visible { "Hide" } else { "Show" },
        );
    }

    if data.rows.is_empty() {
        let empty = RECT {
            left: 20,
            top: ROW_TOP,
            right: width - 20,
            bottom: ROW_TOP + 66,
        };
        rounded(dc, empty, rgb(255, 255, 255), rgb(226, 232, 240));
        text(
            dc,
            normal_font,
            rgb(103, 119, 139),
            RECT {
                left: 38,
                top: empty.top + 10,
                right: empty.right - 18,
                bottom: empty.bottom - 10,
            },
            "No devices found. Select Refresh to scan again.",
        );
    }

    let footer_y = client.bottom - FOOTER_HEIGHT;
    let button_labels = [
        "Refresh",
        "Widget",
        "Tray",
        if data.startup { "Auto On" } else { "Auto Off" },
        "Exit",
    ];
    for (idx, (_, rect)) in button_rects(width, footer_y).into_iter().enumerate() {
        let primary = idx == 0;
        let fill = if primary {
            rgb(39, 111, 194)
        } else {
            rgb(255, 255, 255)
        };
        let edge = if primary { fill } else { rgb(220, 227, 235) };
        let fg = if primary {
            rgb(255, 255, 255)
        } else {
            rgb(65, 80, 99)
        };
        rounded(dc, rect, fill, edge);
        text(dc, normal_font, fg, rect, button_labels[idx]);
    }

    DeleteObject(title_font as _);
    DeleteObject(body_font as _);
    DeleteObject(normal_font as _);
    DeleteObject(small_font as _);
    EndPaint(h, &ps);
}

unsafe extern "system" fn panel_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(h);
            0
        }
        WM_ERASEBKGND => 1,
        WM_LBUTTONUP => {
            let x = (lp as u16 as i16) as i32;
            let y = ((lp >> 16) as u16 as i16) as i32;
            let mut client: RECT = std::mem::zeroed();
            GetClientRect(h, &mut client);
            let action = DATA.lock().ok().and_then(|d| {
                d.as_ref()
                    .and_then(|d| click_action(x, y, client.right, client.bottom, d))
            });
            if let Some(action) = action {
                let owner = OWNER.load(Ordering::Relaxed) as HWND;
                if !owner.is_null() {
                    PostMessageW(owner, crate::panel_message(), action as WPARAM, 0);
                }
            }
            0
        }
        WM_MOUSEWHEEL => {
            if let Ok(mut data) = DATA.lock() {
                if let Some(data) = data.as_mut() {
                    let max_scroll = data.rows.len().saturating_sub(data.visible_rows);
                    if ((wp >> 16) as i16) > 0 {
                        data.scroll = data.scroll.saturating_sub(1);
                    } else {
                        data.scroll = (data.scroll + 1).min(max_scroll);
                    }
                }
            }
            InvalidateRect(h, std::ptr::null(), 0);
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_NCDESTROY => {
            PANEL.store(0, Ordering::Relaxed);
            if let Ok(mut data) = DATA.lock() {
                *data = None;
            }
            DefWindowProcW(h, msg, wp, lp)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

fn visible_limit(rows: usize, screen_h: i32) -> usize {
    rows.min(MAX_ROWS)
        .min(((screen_h - 230) / (ROW_HEIGHT + ROW_GAP)).max(1) as usize)
}

pub fn update(rows: &[DeviceRow], startup: bool) {
    let window = PANEL.load(Ordering::Relaxed) as HWND;
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let visible_rows = visible_limit(rows.len(), screen_h);
    if let Ok(mut data) = DATA.lock() {
        if let Some(current) = data.as_mut() {
            current.rows = rows.to_vec();
            current.startup = startup;
            current.visible_rows = visible_rows;
            current.scroll = current.scroll.min(rows.len().saturating_sub(visible_rows));
        }
    }
    if !window.is_null() && unsafe { IsWindow(window) } != 0 {
        unsafe {
            InvalidateRect(window, std::ptr::null(), 0);
        }
    }
}

pub fn show(host: HWND, inst: HINSTANCE, rows: &[DeviceRow], startup: bool) {
    let old = PANEL.load(Ordering::Relaxed) as HWND;
    if !old.is_null() && unsafe { IsWindow(old) } != 0 {
        update(rows, startup);
        unsafe {
            if IsIconic(old) != 0 {
                ShowWindow(old, SW_RESTORE);
            }
            SetForegroundWindow(old);
        }
        return;
    }
    let class = to_wide(CLASS);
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
    let width = screen_w.saturating_sub(32).clamp(420, 720);
    let visible_rows = visible_limit(rows.len(), screen_h);
    let count = visible_rows.max(1) as i32;
    let height = (190 + count * (ROW_HEIGHT + ROW_GAP)).min((screen_h - 32).max(250));
    let x = ((screen_w - width) / 2).max(0);
    let y = ((screen_h - height) / 2).max(0);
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
    OWNER.store(host as isize, Ordering::Relaxed);
    PANEL.store(window as isize, Ordering::Relaxed);
    if let Ok(mut data) = DATA.lock() {
        *data = Some(PanelData {
            rows: rows.to_vec(),
            startup,
            visible_rows,
            scroll: 0,
        });
    }
    unsafe {
        ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
    }
}
