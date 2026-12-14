use std::ptr::null_mut;
use windows_sys::Win32::Devices::Communication::{
    GetCommState, PurgeComm, SetCommState, SetCommTimeouts, COMMTIMEOUTS, DCB, PURGE_RXCLEAR,
    PURGE_TXCLEAR,
};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
    SetupDiGetDeviceInstanceIdW, SetupDiOpenDevRegKey, DICS_FLAG_GLOBAL, DIGCF_PRESENT, DIREG_DEV,
    HDEVINFO, SP_DEVINFO_DATA,
};
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, ReadFile, WriteFile, OPEN_EXISTING};
use windows_sys::Win32::System::Registry::{RegCloseKey, RegQueryValueExW, HKEY, KEY_READ, REG_SZ};

use crate::drivers::{tick_ms, PollContext};
use crate::hid::{clamp100, hex4};
use crate::types::{DeviceKind, DeviceStatus};
use crate::win32_raii::{from_wide, to_wide, OwnedHandle};

// GUID_DEVCLASS_PORTS = {4D36E978-E325-11CE-BFC1-08002BE10318}
const GUID_DEVCLASS_PORTS: windows_sys::core::GUID = windows_sys::core::GUID {
    data1: 0x4D36E978,
    data2: 0xE325,
    data3: 0x11CE,
    data4: [0xBF, 0xC1, 0x08, 0x00, 0x2B, 0xE1, 0x03, 0x18],
};

struct DevInfoList(HDEVINFO);
impl Drop for DevInfoList {
    fn drop(&mut self) {
        if self.0 != 0 && self.0 != -1 {
            unsafe { SetupDiDestroyDeviceInfoList(self.0) };
        }
    }
}

struct Port {
    name: String,
    pid: u16,
}

fn find_ports() -> Vec<Port> {
    let mut out = Vec::new();
    let di = unsafe {
        SetupDiGetClassDevsW(&GUID_DEVCLASS_PORTS, null_mut(), null_mut(), DIGCF_PRESENT)
    };
    if di == -1 || di == 0 {
        return out;
    }
    let _guard = DevInfoList(di);
    let mut dd: SP_DEVINFO_DATA = unsafe { std::mem::zeroed() };
    dd.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;

    let mut i = 0u32;
    while unsafe { SetupDiEnumDeviceInfo(di, i, &mut dd) } != 0 {
        i += 1;
        let mut inst = [0u16; 512];
        if unsafe { SetupDiGetDeviceInstanceIdW(di, &dd, inst.as_mut_ptr(), 512, null_mut()) } == 0
        {
            continue;
        }
        let id = from_wide(&inst).to_ascii_uppercase();
        let pid = if id.contains("VID_373B&PID_11CB") {
            0x11CB
        } else if id.contains("VID_373B&PID_11CA") {
            0x11CA
        } else {
            continue;
        };
        let k: HKEY =
            unsafe { SetupDiOpenDevRegKey(di, &dd, DICS_FLAG_GLOBAL, 0, DIREG_DEV, KEY_READ) };
        if k == INVALID_HANDLE_VALUE || k.is_null() {
            continue;
        }
        let mut name = [0u16; 32];
        let mut sz = ((name.len() - 1) * 2) as u32;
        let mut typ = 0u32;
        let val = to_wide("PortName");
        let ok = unsafe {
            RegQueryValueExW(
                k,
                val.as_ptr(),
                null_mut(),
                &mut typ,
                name.as_mut_ptr() as *mut u8,
                &mut sz,
            ) == 0
                && typ == REG_SZ
        };
        unsafe { RegCloseKey(k) };
        if ok {
            out.push(Port {
                name: from_wide(&name),
                pid,
            });
        }
    }
    out
}

struct Serial {
    h: OwnedHandle,
}

impl Serial {
    fn open(port: &str) -> Option<Self> {
        let wpath = to_wide(&format!(r"\\.\{}", port));
        let h = OwnedHandle(unsafe {
            CreateFileW(
                wpath.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null_mut(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        });
        if !h.is_valid() {
            return None;
        }
        let mut dcb: DCB = unsafe { std::mem::zeroed() };
        dcb.DCBlength = std::mem::size_of::<DCB>() as u32;
        unsafe { GetCommState(h.0, &mut dcb) };
        dcb.BaudRate = 9600;
        dcb.ByteSize = 8;
        dcb.Parity = 0;
        dcb.StopBits = 0;
        dcb._bitfield = 1 | (1 << 4) | (1 << 12); // fBinary=1, fDtrControl=1, fRtsControl=1
        let mut to: COMMTIMEOUTS = unsafe { std::mem::zeroed() };
        to.ReadIntervalTimeout = 50;
        to.ReadTotalTimeoutConstant = 300;
        to.WriteTotalTimeoutConstant = 300;
        unsafe {
            if SetCommState(h.0, &dcb) == 0 || SetCommTimeouts(h.0, &to) == 0 {
                return None;
            }
            PurgeComm(h.0, PURGE_RXCLEAR | PURGE_TXCLEAR);
        }
        Some(Self { h })
    }

    fn command(&self, cmd: u8, sub: u8) -> Option<Vec<u8>> {
        let mut frame = [0u8; 64];
        frame[0] = 2;
        frame[1] = cmd;
        frame[2] = sub;
        let mut n = 0u32;
        if unsafe { WriteFile(self.h.0, frame.as_ptr(), 64, &mut n, null_mut()) } == 0 || n != 64 {
            return None;
        }
        let mut buf = Vec::new();
        let end = tick_ms() + 800;
        while tick_ms() < end {
            let mut chunk = [0u8; 128];
            let mut got = 0u32;
            if unsafe { ReadFile(self.h.0, chunk.as_mut_ptr(), 128, &mut got, null_mut()) } == 0 {
                return None;
            }
            buf.extend_from_slice(&chunk[..got as usize]);
            while buf.len() >= 64 {
                if buf[1] == cmd && buf[2] == sub {
                    return Some(buf[3..64].to_vec());
                }
                buf.drain(..64);
            }
        }
        None
    }
}

pub fn poll(ctx: &mut PollContext) {
    for p in find_ports() {
        if ctx.is_claimed(0x373B, p.pid) {
            continue;
        }
        let Some(port) = Serial::open(&p.name) else {
            continue;
        };
        let Some(data) = port.command(0x00, 0x04) else {
            continue;
        };
        let mut s = DeviceStatus {
            key: format!("atk-serial:{}", hex4(p.pid)),
            name: "ATK N9 Pro".to_string(),
            kind: DeviceKind::Headset,
            via: if p.pid == 0x11CA {
                "USB cable".to_string()
            } else {
                "2.4 GHz receiver".to_string()
            },
            connected: data.get(1).copied().unwrap_or(0) == 1,
            ..Default::default()
        };
        if s.connected {
            if let Some(d2) = port.command(0x00, 0x03) {
                let b = d2.get(1).copied().unwrap_or(0);
                s.percent = clamp100((b & 0x7F) as i32);
                s.charging = (b & 0x80) != 0;
            }
        }
        ctx.add(s, 0x373B, p.pid);
    }
}
