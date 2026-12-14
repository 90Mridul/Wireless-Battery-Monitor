//! Deterministic RAII wrappers for Win32 handles and GDI objects.
//! Prevents handle/GDI/memory leaks during long-running background operation.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Graphics::Gdi::{
    DeleteDC, DeleteObject, ReleaseDC, HBITMAP, HDC, HFONT, HGDIOBJ,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

pub struct OwnedHandle(pub HANDLE);

impl OwnedHandle {
    pub fn is_valid(&self) -> bool {
        !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if self.is_valid() {
            unsafe { CloseHandle(self.0) };
            self.0 = INVALID_HANDLE_VALUE;
        }
    }
}

pub struct OwnedCompatDc(pub HDC);

impl Drop for OwnedCompatDc {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DeleteDC(self.0) };
            self.0 = std::ptr::null_mut();
        }
    }
}

pub struct OwnedScreenDc(pub HWND, pub HDC);

impl Drop for OwnedScreenDc {
    fn drop(&mut self) {
        if !self.1.is_null() {
            unsafe { ReleaseDC(self.0, self.1) };
            self.1 = std::ptr::null_mut();
        }
    }
}

pub struct OwnedBitmap(pub HBITMAP);

impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DeleteObject(self.0 as HGDIOBJ) };
            self.0 = std::ptr::null_mut();
        }
    }
}

pub struct OwnedFont(pub HFONT);

impl Drop for OwnedFont {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DeleteObject(self.0 as HGDIOBJ) };
            self.0 = std::ptr::null_mut();
        }
    }
}

pub struct OwnedIcon(pub HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DestroyIcon(self.0) };
            self.0 = std::ptr::null_mut();
        }
    }
}
