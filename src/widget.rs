//! Native Win32 layered taskbar widget with zero GDI leaks, fullscreen/auto-hide awareness,
//! and virtual desktop (3-finger swipe) persistence.

use std::cell::RefCell;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::CreateFontW;
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, GdiFlush, GetDC, GetTextExtentPoint32W, GetTextFaceW,
    SelectObject, SetBkMode, SetTextColor, TextOutW, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HFONT, HGDIOBJ, TRANSPARENT,
};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, FindWindowW, GetClientRect,
    GetForegroundWindow, GetWindow, GetWindowRect, IsWindow, IsWindowVisible, LoadCursorW,
    MoveWindow, PostMessageW, RegisterClassExW, SetWindowPos, ShowWindow, UpdateLayeredWindow,
    GW_HWNDPREV, HWND_TOP, HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE, SIZE_RESTORED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_RBUTTONUP, WM_SIZE, WNDCLASSEXW, WS_CHILD, WS_CLIPSIBLINGS,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::config::log_line;
use crate::drivers::tick_ms;
use crate::types::{DeviceKind, WidgetItem};
use crate::win32_raii::{from_wide, to_wide, OwnedBitmap, OwnedCompatDc, OwnedFont, OwnedScreenDc};

const CLASS_NAME: &str = "WirelessBatteryWidgetRust";
const WM_MOUSELEAVE: u32 = 0x02A3;
const EVENT_SYSTEM_DESKTOPSWITCH: u32 = 0x0020;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;

// IVirtualDesktopManager COM GUIDs
const CLSID_VIRTUAL_DESKTOP_MANAGER: windows_sys::core::GUID = windows_sys::core::GUID {
    data1: 0xAA509086,
    data2: 0x5CA9,
    data3: 0x4C25,
    data4: [0x8F, 0x95, 0x58, 0x9D, 0x3C, 0x07, 0xB4, 0x8A],
};
const IID_VIRTUAL_DESKTOP_MANAGER: windows_sys::core::GUID = windows_sys::core::GUID {
    data1: 0xA5CD92FF,
    data2: 0x29BE,
    data3: 0x454C,
    data4: [0x8D, 0x04, 0xD8, 0x28, 0x79, 0xFB, 0x3F, 0x1B],
};

#[repr(C)]
struct IVirtualDesktopManagerVtbl {
    query_interface: unsafe extern "system" fn(
        *mut std::ffi::c_void,
        *const windows_sys::core::GUID,
        *mut *mut std::ffi::c_void,
    ) -> i32,
    add_ref: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    is_window_on_current_virtual_desktop:
        unsafe extern "system" fn(*mut std::ffi::c_void, HWND, *mut i32) -> i32,
    get_window_desktop_id:
        unsafe extern "system" fn(*mut std::ffi::c_void, HWND, *mut windows_sys::core::GUID) -> i32,
    move_window_to_desktop: unsafe extern "system" fn(
        *mut std::ffi::c_void,
        HWND,
        *const windows_sys::core::GUID,
    ) -> i32,
}

/// Ensures a popup widget follows the user onto the active virtual desktop (3-finger swipe).
fn ensure_on_current_virtual_desktop(wnd: HWND) -> bool {
    use windows_sys::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    let initialized = unsafe { CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32) } >= 0;
    let result = unsafe {
        let mut vdm: *mut *const IVirtualDesktopManagerVtbl = null_mut();
        let hr = CoCreateInstance(
            &CLSID_VIRTUAL_DESKTOP_MANAGER,
            null_mut(),
            CLSCTX_ALL,
            &IID_VIRTUAL_DESKTOP_MANAGER,
            &mut vdm as *mut _ as *mut *mut std::ffi::c_void,
        );
        if hr != 0 || vdm.is_null() {
            if initialized {
                CoUninitialize();
            }
            return false;
        }
        let vtbl = &**vdm;
        let mut on_current: i32 = 1;
        let mut ok =
            (vtbl.is_window_on_current_virtual_desktop)(vdm as *mut _, wnd, &mut on_current) == 0;
        if ok && on_current == 0 {
            // Find a window on the current desktop to get the active desktop GUID
            let fg = GetForegroundWindow();
            let mut desktop_id: windows_sys::core::GUID = std::mem::zeroed();
            let mut got_id = !fg.is_null()
                && (vtbl.get_window_desktop_id)(vdm as *mut _, fg, &mut desktop_id) == 0;
            if !got_id {
                // Create a tiny temporary window on the current desktop to read its desktop GUID
                let cls = to_wide("STATIC");
                let empty = to_wide("");
                let tmp = CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    cls.as_ptr(),
                    empty.as_ptr(),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                );
                if !tmp.is_null() {
                    got_id = (vtbl.get_window_desktop_id)(vdm as *mut _, tmp, &mut desktop_id) == 0;
                    DestroyWindow(tmp);
                }
            }
            if got_id {
                ok = (vtbl.move_window_to_desktop)(vdm as *mut _, wnd, &desktop_id) == 0;
            } else {
                ok = false;
            }
            if ok {
                ShowWindow(wnd, SW_HIDE);
                ShowWindow(wnd, SW_SHOWNOACTIVATE);
            }
        }
        (vtbl.release)(vdm as *mut _);
        if initialized {
            CoUninitialize();
        }
        ok
    };
    result
}

struct WidgetState {
    wnd: HWND,
    taskbar: HWND,
    notify: HWND,
    rebar: HWND,
    hook_dt: HWINEVENTHOOK,
    font_icons: OwnedFont,
    font_bolt: OwnedFont,
    font_text: OwnedFont,
    font_dpi: i32,
    click_msg: u32,
    light: bool,
    hover: bool,
    popup: bool,
    items: Vec<WidgetItem>,
    last_tray: RECT,
    last_bar: RECT,
    last_w: i32,
    last_dpi: i32,
    size: SIZE,
    registered: bool,
    position_error_logged: bool,
    desktop_check_ms: u64,
    desktop_error_logged: bool,
}

impl Default for WidgetState {
    fn default() -> Self {
        Self {
            wnd: null_mut(),
            taskbar: null_mut(),
            notify: null_mut(),
            rebar: null_mut(),
            hook_dt: null_mut(),
            font_icons: OwnedFont(null_mut()),
            font_bolt: OwnedFont(null_mut()),
            font_text: OwnedFont(null_mut()),
            font_dpi: 0,
            click_msg: 0,
            light: false,
            hover: false,
            popup: false,
            items: Vec::new(),
            last_tray: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            last_bar: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            last_w: -1,
            last_dpi: 0,
            size: SIZE { cx: 0, cy: 0 },
            registered: false,
            position_error_logged: false,
            desktop_check_ms: 0,
            desktop_error_logged: false,
        }
    }
}

thread_local! {
    static STATE: RefCell<WidgetState> = RefCell::new(WidgetState::default());
}

fn dpi(taskbar: HWND) -> i32 {
    let d = if !taskbar.is_null() {
        unsafe { GetDpiForWindow(taskbar) }
    } else {
        0
    };
    if d != 0 {
        d as i32
    } else {
        96
    }
}

fn px(v: i32, d: i32) -> i32 {
    (v * d + 48) / 96
}

fn glyph(k: DeviceKind, bluetooth: bool) -> u16 {
    match k {
        DeviceKind::Headset => 0xE7F6,
        DeviceKind::Mouse => 0xE962,
        DeviceKind::Keyboard => 0xE765,
        DeviceKind::Gamepad => 0xE7FC,
        DeviceKind::Other => {
            if bluetooth {
                0xE702
            } else {
                0xE772
            }
        }
    }
}
const BOLT_CHAR: u16 = 0xE945;

fn make_font(px_h: i32, face: &str, fallback: &str) -> OwnedFont {
    for (idx, f) in [face, fallback].iter().enumerate() {
        let wf = to_wide(f);
        let h = unsafe {
            CreateFontW(
                -px_h,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1, // DEFAULT_CHARSET
                0,
                0,
                4, // ANTIALIASED_QUALITY
                0,
                wf.as_ptr(),
            )
        };
        if h.is_null() {
            continue;
        }
        let dc = OwnedCompatDc(unsafe { CreateCompatibleDC(null_mut()) });
        let old = unsafe { SelectObject(dc.0, h as HGDIOBJ) };
        let mut got = [0u16; 32];
        unsafe { GetTextFaceW(dc.0, 32, got.as_mut_ptr()) };
        unsafe { SelectObject(dc.0, old) };
        let got_str = from_wide(&got);
        if got_str.eq_ignore_ascii_case(f) || idx == 1 {
            return OwnedFont(h);
        }
        drop(OwnedFont(h));
    }
    OwnedFont(null_mut())
}

struct Mask {
    w: i32,
    h: i32,
    a: Vec<u8>,
}

fn render_mask(s_utf16: &[u16], font: HFONT) -> Mask {
    const SCALE: i32 = 4;
    let mut m = Mask {
        w: 0,
        h: 0,
        a: Vec::new(),
    };
    if s_utf16.is_empty() || font.is_null() {
        return m;
    }
    let dc = OwnedCompatDc(unsafe { CreateCompatibleDC(null_mut()) });
    if dc.0.is_null() {
        return m;
    }
    let old_font = unsafe { SelectObject(dc.0, font as HGDIOBJ) };
    let mut sz = SIZE { cx: 0, cy: 0 };
    unsafe { GetTextExtentPoint32W(dc.0, s_utf16.as_ptr(), s_utf16.len() as i32, &mut sz) };
    let w = sz.cx + 8 * SCALE;
    let h = sz.cy + 8 * SCALE;
    if w <= 0 || h <= 0 {
        unsafe { SelectObject(dc.0, old_font) };
        return m;
    }
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB as u32,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [unsafe { std::mem::zeroed() }],
    };
    let mut bits: *mut std::ffi::c_void = null_mut();
    let bmp = OwnedBitmap(unsafe {
        CreateDIBSection(dc.0, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0)
    });
    if bmp.0.is_null() || bits.is_null() {
        unsafe { SelectObject(dc.0, old_font) };
        return m;
    }
    let old_bmp = unsafe { SelectObject(dc.0, bmp.0 as HGDIOBJ) };
    let total_px = (w * h) as usize;
    unsafe {
        std::ptr::write_bytes(bits as *mut u32, 0, total_px);
        SetBkMode(dc.0, TRANSPARENT as i32);
        SetTextColor(dc.0, 0x00FF_FFFF);
        TextOutW(
            dc.0,
            4 * SCALE,
            4 * SCALE,
            s_utf16.as_ptr(),
            s_utf16.len() as i32,
        );
        GdiFlush();
    }
    let p = unsafe { std::slice::from_raw_parts(bits as *const u32, total_px) };
    let mut x0 = w;
    let mut y0 = h;
    let mut x1 = -1i32;
    let mut y1 = -1i32;
    for y in 0..h {
        for x in 0..w {
            if (p[(y * w + x) as usize] & 0xFF) != 0 {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
    }
    if x1 >= 0 {
        x0 = (x0 / SCALE) * SCALE;
        y0 = (y0 / SCALE) * SCALE;
        x1 = (w - 1).min(((x1 + SCALE) / SCALE) * SCALE - 1);
        y1 = (h - 1).min(((y1 + SCALE) / SCALE) * SCALE - 1);
        m.w = (x1 - x0 + 1) / SCALE;
        m.h = (y1 - y0 + 1) / SCALE;
        m.a = vec![0u8; (m.w * m.h) as usize];
        for y in 0..m.h {
            for x in 0..m.w {
                let mut cov = 0i32;
                for sy in 0..SCALE {
                    for sx in 0..SCALE {
                        cov += (p[((y0 + y * SCALE + sy) * w + x0 + x * SCALE + sx) as usize]
                            & 0xFF) as i32;
                    }
                }
                m.a[(y * m.w + x) as usize] = ((cov + SCALE * SCALE / 2) / (SCALE * SCALE)) as u8;
            }
        }
    }
    unsafe {
        SelectObject(dc.0, old_bmp);
        SelectObject(dc.0, old_font);
    }
    m
}

#[derive(Clone, Copy)]
struct Rgb {
    r: i32,
    g: i32,
    b: i32,
}

struct Canvas {
    w: i32,
    h: i32,
    px: Vec<u32>,
}

impl Canvas {
    fn new(w: i32, h: i32) -> Self {
        Self {
            w,
            h,
            px: vec![0x0100_0000; (w * h) as usize],
        }
    }

    fn blend(&mut self, x: i32, y: i32, c: Rgb, a: i32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a <= 0 {
            return;
        }
        let idx = (y * self.w + x) as usize;
        let d = self.px[idx];
        let inv = 255 - a;
        let da = ((d >> 24) & 255) as i32;
        let dr = ((d >> 16) & 255) as i32;
        let dg = ((d >> 8) & 255) as i32;
        let db = (d & 255) as i32;
        let oa = (a + da * inv / 255) as u32;
        let orr = (c.r * a / 255 + dr * inv / 255) as u32;
        let og = (c.g * a / 255 + dg * inv / 255) as u32;
        let ob = (c.b * a / 255 + db * inv / 255) as u32;
        self.px[idx] = (oa << 24) | (orr << 16) | (og << 8) | ob;
    }

    fn draw(&mut self, m: &Mask, x: i32, y: i32, c: Rgb, alpha: i32) {
        for j in 0..m.h {
            for i in 0..m.w {
                let ma = m.a[(j * m.w + i) as usize] as i32;
                self.blend(x + i, y + j, c, ma * alpha / 255);
            }
        }
    }
}

struct Piece {
    m: Mask,
    color: Rgb,
    alpha: i32,
    gap_after: i32,
}

fn ensure_fonts(st: &mut WidgetState, d: i32) {
    if st.font_dpi == d && !st.font_icons.0.is_null() {
        return;
    }
    st.font_icons = make_font(px(16, d) * 4, "Segoe Fluent Icons", "Segoe MDL2 Assets");
    st.font_bolt = make_font(px(11, d) * 4, "Segoe Fluent Icons", "Segoe MDL2 Assets");
    st.font_text = make_font(px(13, d) * 4, "Segoe UI Variable Text", "Segoe UI");
    st.font_dpi = d;
}

fn layout(st: &mut WidgetState) -> (Vec<Piece>, i32) {
    let d = dpi(st.taskbar);
    ensure_fonts(st, d);
    let fg = if st.light {
        Rgb { r: 0, g: 0, b: 0 }
    } else {
        Rgb {
            r: 255,
            g: 255,
            b: 255,
        }
    };
    let red = if st.light {
        Rgb {
            r: 196,
            g: 30,
            b: 40,
        }
    } else {
        Rgb {
            r: 255,
            g: 90,
            b: 90,
        }
    };
    let charge = if st.light {
        Rgb {
            r: 0,
            g: 120,
            b: 212,
        }
    } else {
        Rgb {
            r: 96,
            g: 205,
            b: 255,
        }
    };

    let icons = st.font_icons.0;
    let bolt = st.font_bolt.0;
    let text = st.font_text.0;

    let mut out = Vec::new();
    if st.items.is_empty() {
        let dash: Vec<u16> = "--".encode_utf16().collect();
        out.push(Piece {
            m: render_mask(&dash, text),
            color: fg,
            alpha: 220,
            gap_after: 0,
        });
    } else {
        for (i, it) in st.items.iter().enumerate() {
            let a = if it.dim { 120 } else { 255 };
            let tc = if it.low { red } else { fg };
            out.push(Piece {
                m: render_mask(&[glyph(it.kind, it.bluetooth)], icons),
                color: fg,
                alpha: a,
                gap_after: px(5, d),
            });
            let t_str = if !it.text.is_empty() {
                it.text.clone()
            } else if it.percent >= 0 {
                format!("{}%", it.percent)
            } else {
                "?".to_string()
            };
            let t_u16: Vec<u16> = t_str.encode_utf16().collect();
            out.push(Piece {
                m: render_mask(&t_u16, text),
                color: tc,
                alpha: a,
                gap_after: if it.charging { px(2, d) } else { 0 },
            });
            if it.charging {
                out.push(Piece {
                    m: render_mask(&[BOLT_CHAR], bolt),
                    color: charge,
                    alpha: a,
                    gap_after: 0,
                });
            }
            if let Some(last) = out.last_mut() {
                last.gap_after = if i + 1 < st.items.len() { px(14, d) } else { 0 };
            }
        }
    }

    let mut width = px(8, d) * 2;
    for p in &out {
        width += p.m.w + p.gap_after;
    }
    (out, width)
}

fn paint_state(st: &mut WidgetState) -> bool {
    if st.wnd.is_null() || st.taskbar.is_null() {
        return false;
    }
    let mut bar = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe { GetClientRect(st.taskbar, &mut bar) };
    let h = bar.bottom - bar.top;
    let (pieces, w) = layout(st);
    if w <= 0 || h <= 0 {
        log_line(&format!("Taskbar widget render skipped: size {}x{}", w, h));
        return false;
    }
    let d = dpi(st.taskbar);
    let mut cv = Canvas::new(w, h);

    if st.hover {
        let inset = px(4, d);
        let r = px(4, d);
        let hc = if st.light {
            Rgb { r: 0, g: 0, b: 0 }
        } else {
            Rgb {
                r: 255,
                g: 255,
                b: 255,
            }
        };
        let ha = if st.light { 20 } else { 26 };
        for y in inset..(h - inset) {
            for x in 0..w {
                let dx = if x < r {
                    r - x
                } else if x >= w - r {
                    x - (w - r - 1)
                } else {
                    0
                };
                let dy = if y < inset + r {
                    inset + r - y
                } else if y >= h - inset - r {
                    y - (h - inset - r - 1)
                } else {
                    0
                };
                if dx * dx + dy * dy <= r * r {
                    cv.blend(x, y, hc, ha);
                }
            }
        }
    }

    let mut x = px(8, d);
    for p in &pieces {
        cv.draw(&p.m, x, (h - p.m.h) / 2, p.color, p.alpha);
        x += p.m.w + p.gap_after;
    }

    let screen = OwnedScreenDc(null_mut(), unsafe { GetDC(null_mut()) });
    let mem = OwnedCompatDc(unsafe { CreateCompatibleDC(screen.1) });
    if mem.0.is_null() {
        log_line("Taskbar widget render failed: CreateCompatibleDC returned null");
        return false;
    }
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB as u32,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [unsafe { std::mem::zeroed() }],
    };
    let mut bits: *mut std::ffi::c_void = null_mut();
    let bmp = OwnedBitmap(unsafe {
        CreateDIBSection(mem.0, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0)
    });
    if bmp.0.is_null() || bits.is_null() {
        log_line("Taskbar widget render failed: CreateDIBSection returned null");
        return false;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(cv.px.as_ptr(), bits as *mut u32, cv.px.len());
    }
    let old_bmp = unsafe { SelectObject(mem.0, bmp.0 as HGDIOBJ) };
    st.size = SIZE { cx: w, cy: h };
    let mut sz = SIZE { cx: w, cy: h };
    let mut src = POINT { x: 0, y: 0 };
    let bf = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let updated = unsafe {
        UpdateLayeredWindow(
            st.wnd,
            screen.1,
            null_mut(),
            &mut sz,
            mem.0,
            &mut src,
            0,
            &bf,
            ULW_ALPHA,
        )
    };
    unsafe { SelectObject(mem.0, old_bmp) };
    if updated == 0 {
        let error = unsafe { windows_sys::Win32::Foundation::GetLastError() };
        log_line(&format!("Taskbar widget layered update failed: {error}"));
        return false;
    }
    st.last_w = -1;
    true
}

fn reposition_state(st: &mut WidgetState, force_desktop_sync: bool) -> bool {
    if st.wnd.is_null()
        || unsafe { IsWindow(st.wnd) } == 0
        || st.taskbar.is_null()
        || unsafe { IsWindow(st.taskbar) } == 0
    {
        return false;
    }

    let now = tick_ms();
    if st.popup && (force_desktop_sync || now.saturating_sub(st.desktop_check_ms) >= 1_000) {
        st.desktop_check_ms = now;
        if ensure_on_current_virtual_desktop(st.wnd) {
            st.desktop_error_logged = false;
        } else if !st.desktop_error_logged {
            log_line("Virtual desktop synchronization is unavailable; will retry");
            st.desktop_error_logged = true;
        }
    }

    // Keep this window in the taskbar's Z-order band instead of hiding it based on
    // foreground-window notifications, which can be transient during normal app switches.
    let was_hidden = unsafe { IsWindowVisible(st.wnd) } == 0;

    let cur_dpi = dpi(st.taskbar);
    if cur_dpi != st.last_dpi {
        st.last_dpi = cur_dpi;
        paint_state(st);
    }

    let tray_cls = to_wide("TrayNotifyWnd");
    let tray = unsafe { FindWindowExW(st.taskbar, null_mut(), tray_cls.as_ptr(), null_mut()) };
    if tray.is_null() {
        return true;
    }

    let mut tr = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let mut bar = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        GetWindowRect(tray, &mut tr);
        GetWindowRect(st.taskbar, &mut bar);
    }

    let mut p = POINT {
        x: tr.left,
        y: bar.top,
    };
    unsafe { windows_sys::Win32::Graphics::Gdi::ScreenToClient(st.taskbar, &mut p) };
    let left = p.x - st.size.cx - px(2, cur_dpi);
    let x = if st.popup {
        tr.left - st.size.cx - px(2, cur_dpi)
    } else {
        left
    };
    let y = if st.popup { bar.top } else { 0 };

    if !st.rebar.is_null() && unsafe { IsWindow(st.rebar) } != 0 {
        let mut rr = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe { GetWindowRect(st.rebar, &mut rr) };
        let mut tl = POINT {
            x: rr.left,
            y: rr.top,
        };
        unsafe { windows_sys::Win32::Graphics::Gdi::ScreenToClient(st.taskbar, &mut tl) };
        if tl.x + (rr.right - rr.left) > left && left > tl.x {
            unsafe { MoveWindow(st.rebar, tl.x, tl.y, left - tl.x, rr.bottom - rr.top, 1) };
        }
    }

    let mut covered = false;
    if !st.popup {
        let above = unsafe { GetWindow(st.wnd, GW_HWNDPREV) };
        let mut wr = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let mut ar = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if !above.is_null()
            && unsafe { IsWindowVisible(above) } != 0
            && unsafe { GetWindowRect(st.wnd, &mut wr) } != 0
            && unsafe { GetWindowRect(above, &mut ar) } != 0
        {
            covered = wr.left < ar.right
                && wr.right > ar.left
                && wr.top < ar.bottom
                && wr.bottom > ar.top;
        }
    }

    let same_rect = tr.left == st.last_tray.left
        && tr.top == st.last_tray.top
        && tr.right == st.last_tray.right
        && tr.bottom == st.last_tray.bottom
        && bar.left == st.last_bar.left
        && bar.top == st.last_bar.top
        && bar.right == st.last_bar.right
        && bar.bottom == st.last_bar.bottom;

    if !force_desktop_sync && !was_hidden && !covered && same_rect && st.last_w == st.size.cx {
        return true;
    }

    st.last_tray = tr;
    st.last_bar = bar;
    st.last_w = st.size.cx;

    let positioned = unsafe {
        SetWindowPos(
            st.wnd,
            HWND_TOP,
            x,
            y,
            st.size.cx,
            st.size.cy,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    };
    if positioned == 0 && !st.position_error_logged {
        let error = unsafe { windows_sys::Win32::Foundation::GetLastError() };
        log_line(&format!("Taskbar widget positioning failed: {error}"));
        st.position_error_logged = true;
    } else if positioned != 0 {
        st.position_error_logged = false;
    }
    true
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    _hwnd: HWND,
    _id_obj: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    let force = event == EVENT_SYSTEM_DESKTOPSWITCH;
    STATE.with(|s| {
        if let Ok(mut st) = s.try_borrow_mut() {
            reposition_state(&mut st, force);
        }
    });
}

unsafe extern "system" fn widget_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            STATE.with(|s| {
                let mut st = s.borrow_mut();
                if !st.hover {
                    st.hover = true;
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: h,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut tme);
                    paint_state(&mut st);
                    reposition_state(&mut st, false);
                }
            });
            0
        }
        WM_MOUSELEAVE => {
            STATE.with(|s| {
                let mut st = s.borrow_mut();
                st.hover = false;
                paint_state(&mut st);
                reposition_state(&mut st, false);
            });
            0
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            STATE.with(|s| {
                let st = s.borrow();
                if !st.notify.is_null() {
                    PostMessageW(st.notify, st.click_msg, msg as WPARAM, 0);
                }
            });
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

pub fn create(
    inst: windows_sys::Win32::Foundation::HINSTANCE,
    notify_wnd: HWND,
    click_msg: u32,
    light: bool,
) -> bool {
    destroy();
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        let tray_wnd_cls = to_wide("Shell_TrayWnd");
        let taskbar = unsafe { FindWindowW(tray_wnd_cls.as_ptr(), null_mut()) };
        if taskbar.is_null() {
            return false;
        }
        let tn_cls = to_wide("TrayNotifyWnd");
        if unsafe { FindWindowExW(taskbar, null_mut(), tn_cls.as_ptr(), null_mut()) }.is_null() {
            return false;
        }
        let mut tb = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe { GetWindowRect(taskbar, &mut tb) };
        if tb.bottom - tb.top > tb.right - tb.left {
            return false; // vertical taskbar
        }

        let xaml_cls = to_wide("Windows.UI.Composition.DesktopWindowContentBridge");
        let rebar_cls = to_wide("ReBarWindow32");
        let xaml_taskbar =
            unsafe { FindWindowExW(taskbar, null_mut(), xaml_cls.as_ptr(), null_mut()) };
        // Prefer a taskbar child so Windows carries it across virtual desktops with the shell.
        // Fall back to an owned popup only if layered child rendering is unavailable.
        st.popup = false;
        st.rebar = if !xaml_taskbar.is_null() {
            null_mut()
        } else {
            unsafe { FindWindowExW(taskbar, null_mut(), rebar_cls.as_ptr(), null_mut()) }
        };

        st.taskbar = taskbar;
        st.notify = notify_wnd;
        st.click_msg = click_msg;
        st.light = light;

        let wcls = to_wide(CLASS_NAME);
        if !st.registered {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(widget_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: inst,
                hIcon: null_mut(),
                hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
                hbrBackground: null_mut(),
                lpszMenuName: null_mut(),
                lpszClassName: wcls.as_ptr(),
                hIconSm: null_mut(),
            };
            st.registered = unsafe { RegisterClassExW(&wc) } != 0;
        }

        let empty = to_wide("");
        st.wnd = if st.popup {
            unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    wcls.as_ptr(),
                    empty.as_ptr(),
                    WS_POPUP | WS_CLIPSIBLINGS,
                    0,
                    0,
                    1,
                    1,
                    taskbar,
                    null_mut(),
                    inst,
                    null_mut(),
                )
            }
        } else {
            unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_NOACTIVATE,
                    wcls.as_ptr(),
                    empty.as_ptr(),
                    WS_CHILD | WS_CLIPSIBLINGS,
                    0,
                    0,
                    1,
                    1,
                    taskbar,
                    null_mut(),
                    inst,
                    null_mut(),
                )
            }
        };
        if st.wnd.is_null() && !st.popup {
            let error = unsafe { windows_sys::Win32::Foundation::GetLastError() };
            log_line(&format!(
                "Taskbar child window creation failed: {error}; using popup fallback"
            ));
            st.popup = true;
            st.wnd = unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    wcls.as_ptr(),
                    empty.as_ptr(),
                    WS_POPUP | WS_CLIPSIBLINGS,
                    0,
                    0,
                    1,
                    1,
                    taskbar,
                    null_mut(),
                    inst,
                    null_mut(),
                )
            };
        }
        if st.wnd.is_null() {
            log_line("Taskbar widget creation failed: CreateWindowExW returned null");
            st.popup = false;
            st.taskbar = null_mut();
            return false;
        }
        log_line(&format!(
            "Taskbar widget window created: popup={}",
            st.popup
        ));

        // Follow virtual desktop switches without tracking ordinary foreground changes.
        st.hook_dt = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_DESKTOPSWITCH,
                EVENT_SYSTEM_DESKTOPSWITCH,
                null_mut(),
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        st.last_dpi = dpi(st.taskbar);
        let mut rendered = paint_state(&mut st);
        if !rendered && st.popup {
            log_line("Taskbar widget popup failed to render");
            unsafe { DestroyWindow(st.wnd) };
            st.wnd = null_mut();
            st.popup = false;
            st.taskbar = null_mut();
            return false;
        }
        if !rendered {
            unsafe { DestroyWindow(st.wnd) };
            st.popup = true;
            st.wnd = unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    wcls.as_ptr(),
                    empty.as_ptr(),
                    WS_POPUP | WS_CLIPSIBLINGS,
                    0,
                    0,
                    1,
                    1,
                    taskbar,
                    null_mut(),
                    inst,
                    null_mut(),
                )
            };
            rendered = !st.wnd.is_null() && paint_state(&mut st);
            if !rendered {
                log_line("Taskbar widget fallback window failed to render");
                if !st.wnd.is_null() {
                    unsafe { DestroyWindow(st.wnd) };
                    st.wnd = null_mut();
                }
                st.popup = false;
                st.taskbar = null_mut();
                return false;
            }
        }
        st.last_w = -1;
        let positioned = reposition_state(&mut st, false);
        unsafe { ShowWindow(st.wnd, SW_SHOWNOACTIVATE) };
        let mut final_rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe { GetWindowRect(st.wnd, &mut final_rect) };
        log_line(&format!(
            "Taskbar widget shown: positioned={} visible={} rect={},{},{}x{}",
            positioned,
            unsafe { IsWindowVisible(st.wnd) } != 0,
            final_rect.left,
            final_rect.top,
            final_rect.right - final_rect.left,
            final_rect.bottom - final_rect.top
        ));
        true
    })
}

pub fn destroy() {
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        if !st.hook_dt.is_null() {
            unsafe { UnhookWinEvent(st.hook_dt) };
            st.hook_dt = null_mut();
        }
        if !st.rebar.is_null()
            && unsafe { IsWindow(st.rebar) } != 0
            && !st.taskbar.is_null()
            && unsafe { IsWindow(st.taskbar) } != 0
        {
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            unsafe {
                GetClientRect(st.taskbar, &mut r);
                PostMessageW(
                    st.taskbar,
                    WM_SIZE,
                    SIZE_RESTORED as usize,
                    ((r.bottom & 0xFFFF) << 16 | (r.right & 0xFFFF)) as isize,
                );
            }
        }
        st.rebar = null_mut();
        if !st.wnd.is_null() {
            unsafe { DestroyWindow(st.wnd) };
            st.wnd = null_mut();
        }
        st.taskbar = null_mut();
        st.hover = false;
        st.popup = false;
        st.position_error_logged = false;
        st.desktop_check_ms = 0;
        st.desktop_error_logged = false;
    });
}

pub fn alive() -> bool {
    STATE.with(|s| {
        let st = s.borrow();
        !st.wnd.is_null()
            && unsafe { IsWindow(st.wnd) } != 0
            && !st.taskbar.is_null()
            && unsafe { IsWindow(st.taskbar) } != 0
    })
}

pub fn set_items(items: Vec<WidgetItem>) {
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.items = items;
        paint_state(&mut st);
        reposition_state(&mut st, false);
    });
}

pub fn set_light_theme(light: bool) {
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.light = light;
        paint_state(&mut st);
    });
}

pub fn reposition() -> bool {
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        reposition_state(&mut st, false)
    })
}

/// Keeps the popup menu host topmost when showing a context menu so it never appears behind the taskbar.
pub fn ensure_menu_topmost(menu_hwnd: HWND) {
    unsafe {
        SetWindowPos(
            menu_hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}
