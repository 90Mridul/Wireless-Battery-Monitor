//! System tray icon management with deterministic RAII HICON cleanup (zero icon handle leaks).

use std::ptr::null_mut;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW, SelectObject, SetBkMode,
    SetTextColor, TextOutW, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
    TRANSPARENT,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, GetSystemMetrics, LoadIconW, HICON, ICONINFO, SM_CXSMICON, SM_CYSMICON,
};

use crate::win32_raii::{to_wide, OwnedBitmap, OwnedCompatDc, OwnedIcon};

fn copy_wide(dst: &mut [u16], s: &str) {
    let w = to_wide(s);
    let n = w.len().min(dst.len());
    dst[..n].copy_from_slice(&w[..n]);
    if !dst.is_empty() {
        dst[dst.len() - 1] = 0;
    }
}

/// Renders a crisp 16x16/DPI-scaled tray icon with the battery percentage number (or app icon if none).
pub fn make_percent_icon(percent: i32, low: bool, charging: bool, light_theme: bool) -> OwnedIcon {
    let w = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
    let h = unsafe { GetSystemMetrics(SM_CYSMICON) }.max(16);

    let dc = OwnedCompatDc(unsafe { CreateCompatibleDC(null_mut()) });
    if dc.0.is_null() {
        return OwnedIcon(null_mut());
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
    let color_bmp = OwnedBitmap(unsafe {
        CreateDIBSection(dc.0, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0)
    });
    if color_bmp.0.is_null() || bits.is_null() {
        return OwnedIcon(null_mut());
    }

    let old_bmp = unsafe { SelectObject(dc.0, color_bmp.0 as HGDIOBJ) };
    unsafe { std::ptr::write_bytes(bits as *mut u32, 0, (w * h) as usize) };

    let txt = if percent >= 0 {
        format!("{}", percent)
    } else {
        "?".to_string()
    };
    let font_face = to_wide("Segoe UI");
    let font_h = if txt.len() >= 3 {
        (h * 7) / 10
    } else {
        (h * 8) / 10
    };
    let font = unsafe {
        CreateFontW(
            -font_h,
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            1,
            0,
            0,
            4,
            0,
            font_face.as_ptr(),
        )
    };
    let old_font = if !font.is_null() {
        unsafe { SelectObject(dc.0, font as HGDIOBJ) }
    } else {
        null_mut()
    };

    let color: u32 = if low {
        0x0040_40FF // red (BGR)
    } else if charging {
        0x00FF_B040 // cyan-blue (BGR)
    } else if light_theme {
        0x0010_1010
    } else {
        0x00FF_FFFF
    };
    let wtxt: Vec<u16> = txt.encode_utf16().collect();
    unsafe {
        SetBkMode(dc.0, TRANSPARENT as i32);
        SetTextColor(dc.0, color);
        TextOutW(dc.0, 0, (h - font_h) / 2, wtxt.as_ptr(), wtxt.len() as i32);
    }

    // Fix alpha channel on GDI-drawn pixels so the icon is opaque where text was drawn
    let px = unsafe { std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize) };
    for p in px.iter_mut() {
        if (*p & 0x00FF_FFFF) != 0 {
            *p |= 0xFF00_0000;
        }
    }

    if !old_font.is_null() {
        unsafe { SelectObject(dc.0, old_font) };
    }
    if !font.is_null() {
        unsafe { windows_sys::Win32::Graphics::Gdi::DeleteObject(font as HGDIOBJ) };
    }
    unsafe { SelectObject(dc.0, old_bmp) };

    let mask_bmp = OwnedBitmap(unsafe { CreateBitmap(w, h, 1, 1, null_mut()) });
    let mut ii = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bmp.0,
        hbmColor: color_bmp.0,
    };
    OwnedIcon(unsafe { CreateIconIndirect(&mut ii) })
}

pub fn load_app_icon(inst: windows_sys::Win32::Foundation::HINSTANCE) -> HICON {
    unsafe { LoadIconW(inst, 101 as *const u16) }
}

pub fn add_or_update_tray_icon(
    hwnd: HWND,
    id: u32,
    callback_msg: u32,
    icon: HICON,
    tip: &str,
    exists: bool,
) -> bool {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = id;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = callback_msg;
    nid.hIcon = icon;
    copy_wide(&mut nid.szTip, tip);
    unsafe { Shell_NotifyIconW(if exists { NIM_MODIFY } else { NIM_ADD }, &mut nid) != 0 }
}

pub fn remove_tray_icon(hwnd: HWND, id: u32) {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = id;
    unsafe { Shell_NotifyIconW(NIM_DELETE, &mut nid) };
}

pub fn show_low_battery_balloon(hwnd: HWND, id: u32, title: &str, body: &str) {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = id;
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = NIIF_WARNING;
    copy_wide(&mut nid.szInfoTitle, title);
    copy_wide(&mut nid.szInfo, body);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &mut nid) };
}
