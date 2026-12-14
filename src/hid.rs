//! Thin Win32 HID layer shared by all drivers.
//! Uses RAII handles so no device handles, event handles, or preparsed data ever leak.

use std::ptr::null_mut;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HidD_FlushQueue, HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetFeature, HidD_GetHidGuid,
    HidD_GetPreparsedData, HidD_GetProductString, HidD_SetFeature, HidP_GetCaps, HIDD_ATTRIBUTES,
    HIDP_CAPS, PHIDP_PREPARSED_DATA,
};
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::Win32::System::IO::{CancelIo, GetOverlappedResult, OVERLAPPED};

use crate::types::DeviceKind;
use crate::win32_raii::{from_wide, to_wide, OwnedHandle};

#[derive(Clone, Debug)]
pub struct HidColl {
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    pub iface: i32,
    pub usage_page: u16,
    pub usage: u16,
    pub in_len: u16,
    pub out_len: u16,
    pub feat_len: u16,
}

struct DevInfoList(HDEVINFO);
impl Drop for DevInfoList {
    fn drop(&mut self) {
        if self.0 != 0 && self.0 != -1 {
            unsafe { SetupDiDestroyDeviceInfoList(self.0) };
        }
    }
}

pub fn enum_hid() -> Vec<HidColl> {
    let mut out = Vec::new();
    let mut hid_guid = unsafe { std::mem::zeroed() };
    unsafe { HidD_GetHidGuid(&mut hid_guid) };

    let di = unsafe {
        SetupDiGetClassDevsW(
            &hid_guid,
            null_mut(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if di == -1 || di == 0 {
        return out;
    }
    let _di_guard = DevInfoList(di);

    let mut ifd: SP_DEVICE_INTERFACE_DATA = unsafe { std::mem::zeroed() };
    ifd.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;

    let mut i = 0u32;
    while unsafe { SetupDiEnumDeviceInterfaces(di, null_mut(), &hid_guid, i, &mut ifd) } != 0 {
        i += 1;
        let mut need = 0u32;
        unsafe {
            windows_sys::Win32::Devices::DeviceAndDriverInstallation::SetupDiGetDeviceInterfaceDetailW(
                di,
                &ifd,
                null_mut(),
                0,
                &mut need,
                null_mut(),
            );
        }
        if need < std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 {
            continue;
        }
        let mut buf = vec![0u8; need as usize];
        let det = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
        unsafe {
            (*det).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        }
        let ok = unsafe {
            windows_sys::Win32::Devices::DeviceAndDriverInstallation::SetupDiGetDeviceInterfaceDetailW(
                di,
                &ifd,
                det,
                need,
                null_mut(),
                null_mut(),
            )
        };
        if ok == 0 {
            continue;
        }

        let path_ptr = unsafe { (*det).DevicePath.as_ptr() };
        let mut len = 0usize;
        unsafe {
            while *path_ptr.add(len) != 0 {
                len += 1;
            }
        }
        let path_wide = unsafe { std::slice::from_raw_parts(path_ptr, len) };
        let path = String::from_utf16_lossy(path_wide);

        let wpath = to_wide(&path);
        let h = OwnedHandle(unsafe {
            CreateFileW(
                wpath.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null_mut(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        });
        if !h.is_valid() {
            continue;
        }

        let mut attrs: HIDD_ATTRIBUTES = unsafe { std::mem::zeroed() };
        attrs.Size = std::mem::size_of::<HIDD_ATTRIBUTES>() as u32;
        let mut vid = 0u16;
        let mut pid = 0u16;
        if unsafe { HidD_GetAttributes(h.0, &mut attrs) } != 0 {
            vid = attrs.VendorID;
            pid = attrs.ProductID;
        }

        let mut caps: HIDP_CAPS = unsafe { std::mem::zeroed() };
        let mut pp: PHIDP_PREPARSED_DATA = 0;
        if unsafe { HidD_GetPreparsedData(h.0, &mut pp) } != 0 && pp != 0 {
            unsafe {
                HidP_GetCaps(pp, &mut caps);
                HidD_FreePreparsedData(pp);
            }
        }

        let lower = path.to_ascii_lowercase();
        let iface = if let Some(idx) = lower.find("&mi_") {
            let hex_part: String = lower[idx + 4..]
                .chars()
                .take_while(|c| c.is_ascii_hexdigit())
                .collect();
            i32::from_str_radix(&hex_part, 16).unwrap_or(-1)
        } else {
            -1
        };

        out.push(HidColl {
            path,
            vid,
            pid,
            iface,
            usage_page: caps.UsagePage,
            usage: caps.Usage,
            in_len: caps.InputReportByteLength,
            out_len: caps.OutputReportByteLength,
            feat_len: caps.FeatureReportByteLength,
        });
    }

    out
}

pub struct HidDev {
    handle: OwnedHandle,
    overlapped: bool,
    coll: HidColl,
}

impl HidDev {
    pub fn open(c: &HidColl) -> Option<Self> {
        let wpath = to_wide(&c.path);
        let h = OwnedHandle(unsafe {
            CreateFileW(
                wpath.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null_mut(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            )
        });
        if !h.is_valid() {
            return None;
        }
        Some(Self {
            handle: h,
            overlapped: true,
            coll: c.clone(),
        })
    }

    pub fn open_feature_only(c: &HidColl) -> Option<Self> {
        let wpath = to_wide(&c.path);
        let h = OwnedHandle(unsafe {
            CreateFileW(
                wpath.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null_mut(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        });
        if !h.is_valid() {
            return None;
        }
        Some(Self {
            handle: h,
            overlapped: false,
            coll: c.clone(),
        })
    }

    pub fn coll(&self) -> &HidColl {
        &self.coll
    }

    pub fn write(&self, data: &[u8], timeout_ms: u32) -> bool {
        if !self.overlapped || self.coll.out_len == 0 || data.is_empty() {
            return false;
        }
        let mut buf = vec![0u8; self.coll.out_len as usize];
        let copy_len = buf.len().min(data.len());
        buf[..copy_len].copy_from_slice(&data[..copy_len]);

        let evt = OwnedHandle(unsafe { CreateEventW(null_mut(), 1, 0, null_mut()) });
        if !evt.is_valid() {
            return false;
        }
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = evt.0;

        let mut n = 0u32;
        let ok_imm = unsafe {
            WriteFile(
                self.handle.0,
                buf.as_ptr(),
                buf.len() as u32,
                null_mut(),
                &mut ov,
            )
        };
        if ok_imm != 0 || unsafe { GetLastError() } == ERROR_IO_PENDING {
            if unsafe { WaitForSingleObject(ov.hEvent, timeout_ms) } == WAIT_OBJECT_0 {
                unsafe { GetOverlappedResult(self.handle.0, &ov, &mut n, 0) != 0 }
            } else {
                unsafe {
                    CancelIo(self.handle.0);
                    GetOverlappedResult(self.handle.0, &ov, &mut n, 1) != 0
                }
            }
        } else {
            false
        }
    }

    pub fn read(&self, timeout_ms: u32) -> Option<Vec<u8>> {
        if !self.overlapped || self.coll.in_len == 0 {
            return None;
        }
        let mut tmp = vec![0u8; self.coll.in_len as usize];
        let evt = OwnedHandle(unsafe { CreateEventW(null_mut(), 1, 0, null_mut()) });
        if !evt.is_valid() {
            return None;
        }
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = evt.0;

        let mut got = 0u32;
        let ok_imm = unsafe {
            ReadFile(
                self.handle.0,
                tmp.as_mut_ptr(),
                tmp.len() as u32,
                null_mut(),
                &mut ov,
            )
        };
        let done = if ok_imm != 0 || unsafe { GetLastError() } == ERROR_IO_PENDING {
            if timeout_ms > 0
                && unsafe { WaitForSingleObject(ov.hEvent, timeout_ms) } == WAIT_OBJECT_0
            {
                unsafe { GetOverlappedResult(self.handle.0, &ov, &mut got, 0) != 0 }
            } else {
                unsafe {
                    CancelIo(self.handle.0);
                    GetOverlappedResult(self.handle.0, &ov, &mut got, 1) != 0
                }
            }
        } else {
            false
        };

        if !done || got == 0 {
            return None;
        }
        let off = if tmp[0] == 0 { 1 } else { 0 };
        let end = (got as usize).min(tmp.len());
        if off >= end {
            return Some(Vec::new());
        }
        Some(tmp[off..end].to_vec())
    }

    pub fn flush(&self) {
        if self.handle.is_valid() {
            unsafe { HidD_FlushQueue(self.handle.0) };
        }
    }

    pub fn set_feature(&self, data: &[u8]) -> bool {
        if self.coll.feat_len == 0 || data.is_empty() {
            return false;
        }
        let mut buf = vec![0u8; self.coll.feat_len as usize];
        let copy_len = buf.len().min(data.len());
        buf[..copy_len].copy_from_slice(&data[..copy_len]);
        unsafe { HidD_SetFeature(self.handle.0, buf.as_ptr() as *const _, buf.len() as u32) != 0 }
    }

    pub fn get_feature(&self, report_id: u8) -> Option<Vec<u8>> {
        if self.coll.feat_len == 0 {
            return None;
        }
        let mut buf = vec![0u8; self.coll.feat_len as usize];
        buf[0] = report_id;
        let ok = unsafe {
            HidD_GetFeature(self.handle.0, buf.as_mut_ptr() as *mut _, buf.len() as u32) != 0
        };
        if ok {
            Some(buf)
        } else {
            None
        }
    }
}

pub fn hid_product(c: &HidColl) -> String {
    let wpath = to_wide(&c.path);
    let h = OwnedHandle(unsafe {
        CreateFileW(
            wpath.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null_mut(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    });
    if !h.is_valid() {
        return String::new();
    }
    let mut name = [0u16; 128];
    let ok = unsafe {
        HidD_GetProductString(
            h.0,
            name.as_mut_ptr() as *mut _,
            ((name.len() - 1) * 2) as u32,
        )
    };
    if ok == 0 {
        return String::new();
    }
    from_wide(&name).trim_end().to_string()
}

pub fn hex4(v: u16) -> String {
    format!("{:04X}", v)
}

pub fn clamp100(v: i32) -> i32 {
    v.clamp(0, 100)
}

pub fn map_to_100(v: i32, lo: i32, hi: i32) -> i32 {
    if hi <= lo {
        return clamp100(v);
    }
    clamp100((v - lo) * 100 / (hi - lo))
}

pub fn interpolate(mv: i32, mv_table: &[i32], pct_table: &[i32]) -> i32 {
    let n = mv_table.len().min(pct_table.len());
    if n == 0 {
        return 0;
    }
    if mv >= mv_table[0] {
        return pct_table[0];
    }
    for i in 1..n {
        if mv >= mv_table[i] {
            let span = mv_table[i - 1] - mv_table[i];
            let div = if span != 0 { span } else { 1 };
            return pct_table[i] + (pct_table[i - 1] - pct_table[i]) * (mv - mv_table[i]) / div;
        }
    }
    pct_table[n - 1]
}

pub fn guess_kind(name: &str) -> DeviceKind {
    let n = name.to_ascii_lowercase();
    if n.contains("mouse") || n.contains("mice") || n.contains("trackball") {
        return DeviceKind::Mouse;
    }
    if n.contains("keyboard") || n.contains("keys") {
        return DeviceKind::Keyboard;
    }
    if n.contains("controller")
        || n.contains("gamepad")
        || n.contains("xbox")
        || n.contains("dualsense")
        || n.contains("dualshock")
        || n.contains("joy-con")
    {
        return DeviceKind::Gamepad;
    }
    if n.contains("head")
        || n.contains("buds")
        || n.contains("pods")
        || n.contains("ear")
        || n.contains("wh-")
        || n.contains("wf-")
        || n.contains("audio")
        || n.contains("speaker")
        || n.contains("arctis")
        || n.contains("cloud")
        || n.contains("void")
        || n.contains("virtuoso")
    {
        return DeviceKind::Headset;
    }
    DeviceKind::Other
}

pub fn kind_from_collections(all: &[HidColl], vid: u16, pid: u16) -> DeviceKind {
    let mut mouse = false;
    let mut pad = false;
    let mut kbd = false;
    for c in all {
        if c.vid != vid || c.pid != pid || c.usage_page != 0x01 {
            continue;
        }
        mouse |= c.usage == 0x02;
        pad |= c.usage == 0x04 || c.usage == 0x05;
        kbd |= c.usage == 0x06;
    }
    if mouse {
        DeviceKind::Mouse
    } else if pad {
        DeviceKind::Gamepad
    } else if kbd {
        DeviceKind::Keyboard
    } else {
        DeviceKind::Other
    }
}
