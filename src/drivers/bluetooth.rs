use std::collections::HashMap;
use std::ptr::null_mut;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_Status, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo,
    SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW, SetupDiGetDevicePropertyW, CR_SUCCESS,
    DIGCF_ALLCLASSES, DIGCF_PRESENT, DN_HAS_PROBLEM, HDEVINFO, SP_DEVINFO_DATA,
};
use windows_sys::Win32::Devices::Properties::{
    DEVPKEY_Device_ContainerId, DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_FriendlyName, DEVPROPKEY,
    DEVPROP_TYPE_BOOLEAN, DEVPROP_TYPE_BYTE, DEVPROP_TYPE_STRING, DEVPROP_TYPE_UINT32,
};
use windows_sys::Win32::System::Com::StringFromGUID2;

use crate::drivers::PollContext;
use crate::hid::guess_kind;
use crate::types::{DeviceKind, DeviceStatus};
use crate::win32_raii::from_wide;

const BT_BATTERY: DEVPROPKEY = DEVPROPKEY {
    fmtid: windows_sys::core::GUID {
        data1: 0x104EA319,
        data2: 0x6EE2,
        data3: 0x4701,
        data4: [0xBD, 0x47, 0x8D, 0xDB, 0xF4, 0x25, 0xBB, 0xE5],
    },
    pid: 2,
};

const IS_CONNECTED: DEVPROPKEY = DEVPROPKEY {
    fmtid: windows_sys::core::GUID {
        data1: 0x83DA6326,
        data2: 0x97A6,
        data3: 0x4088,
        data4: [0x94, 0x53, 0xA1, 0x92, 0x3F, 0x57, 0x3B, 0x29],
    },
    pid: 15,
};

const CLASS_OF_DEVICE: DEVPROPKEY = DEVPROPKEY {
    fmtid: windows_sys::core::GUID {
        data1: 0x2BD67D8B,
        data2: 0x8BEB,
        data3: 0x48D5,
        data4: [0x87, 0xE0, 0x6C, 0xDA, 0x34, 0x28, 0x04, 0x0A],
    },
    pid: 10,
};

struct DevInfoList(HDEVINFO);
impl Drop for DevInfoList {
    fn drop(&mut self) {
        if self.0 != 0 && self.0 != -1 {
            unsafe { SetupDiDestroyDeviceInfoList(self.0) };
        }
    }
}

fn kind_from_cod(cod: u32) -> DeviceKind {
    let major = (cod >> 8) & 0x1F;
    let minor = (cod >> 2) & 0x3F;
    if major == 0x04 {
        return DeviceKind::Headset;
    }
    if major == 0x05 {
        if (minor & 0x0F) == 0x01 || (minor & 0x0F) == 0x02 {
            return DeviceKind::Gamepad;
        }
        if (minor >> 4) == 1 {
            return DeviceKind::Keyboard;
        }
        if (minor >> 4) == 2 {
            return DeviceKind::Mouse;
        }
    }
    DeviceKind::Other
}

fn str_prop(di: HDEVINFO, dd: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> String {
    let mut t = 0u32;
    let mut buf = [0u16; 256];
    let ok = unsafe {
        SetupDiGetDevicePropertyW(
            di,
            dd,
            key,
            &mut t,
            buf.as_mut_ptr() as *mut u8,
            ((buf.len() - 1) * 2) as u32,
            null_mut(),
            0,
        )
    };
    if ok != 0 && t == DEVPROP_TYPE_STRING {
        from_wide(&buf)
    } else {
        String::new()
    }
}

fn strip_service_suffix(mut n: String) -> String {
    for suf in [
        " Hands-Free AG",
        " Hands-Free",
        " Avrcp Transport",
        " Stereo",
        " Audio Gateway",
    ] {
        if n.len() > suf.len() && n.ends_with(suf) {
            n.truncate(n.len() - suf.len());
            return n;
        }
    }
    n
}

struct Found {
    pct: i32,
    name: String,
    connected: bool,
}

pub fn poll(ctx: &mut PollContext) {
    let di = unsafe {
        SetupDiGetClassDevsW(
            null_mut(),
            null_mut(),
            null_mut(),
            DIGCF_ALLCLASSES | DIGCF_PRESENT,
        )
    };
    if di == -1 || di == 0 {
        return;
    }
    let _guard = DevInfoList(di);

    let mut container_name: HashMap<String, String> = HashMap::new();
    let mut container_cod: HashMap<String, u32> = HashMap::new();
    let mut container_conn: HashMap<String, bool> = HashMap::new();
    let mut battery: HashMap<String, Found> = HashMap::new();

    let mut dd: SP_DEVINFO_DATA = unsafe { std::mem::zeroed() };
    dd.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;

    let mut i = 0u32;
    while unsafe { SetupDiEnumDeviceInfo(di, i, &mut dd) } != 0 {
        i += 1;
        let mut inst_buf = [0u16; 512];
        if unsafe { SetupDiGetDeviceInstanceIdW(di, &dd, inst_buf.as_mut_ptr(), 512, null_mut()) }
            == 0
        {
            continue;
        }
        let inst = from_wide(&inst_buf);
        if !(inst.starts_with("BTHENUM\\")
            || inst.starts_with("BTHLE\\")
            || inst.starts_with("BTHLEDEVICE\\"))
        {
            continue;
        }

        let mut container: windows_sys::core::GUID = unsafe { std::mem::zeroed() };
        let mut t = 0u32;
        let cid = if unsafe {
            SetupDiGetDevicePropertyW(
                di,
                &dd,
                &DEVPKEY_Device_ContainerId,
                &mut t,
                &mut container as *mut _ as *mut u8,
                std::mem::size_of::<windows_sys::core::GUID>() as u32,
                null_mut(),
                0,
            )
        } != 0
        {
            let mut g = [0u16; 64];
            unsafe { StringFromGUID2(&container, g.as_mut_ptr(), 64) };
            from_wide(&g)
        } else {
            inst.clone()
        };

        let mut name = str_prop(di, &dd, &DEVPKEY_Device_FriendlyName);
        if name.is_empty() {
            name = str_prop(di, &dd, &DEVPKEY_Device_DeviceDesc);
        }

        if inst.starts_with("BTHENUM\\DEV_") || inst.starts_with("BTHLE\\DEV_") {
            container_name.insert(cid.clone(), name.clone());
            let mut cod = 0u32;
            if unsafe {
                SetupDiGetDevicePropertyW(
                    di,
                    &dd,
                    &CLASS_OF_DEVICE,
                    &mut t,
                    &mut cod as *mut _ as *mut u8,
                    4,
                    null_mut(),
                    0,
                )
            } != 0
                && t == DEVPROP_TYPE_UINT32
            {
                container_cod.insert(cid.clone(), cod);
            }
            let mut conn = 0i8;
            if unsafe {
                SetupDiGetDevicePropertyW(
                    di,
                    &dd,
                    &IS_CONNECTED,
                    &mut t,
                    &mut conn as *mut _ as *mut u8,
                    1,
                    null_mut(),
                    0,
                )
            } != 0
                && t == DEVPROP_TYPE_BOOLEAN
            {
                container_conn.insert(cid.clone(), conn != 0);
            }
        }

        let mut pct = 0u8;
        if unsafe {
            SetupDiGetDevicePropertyW(di, &dd, &BT_BATTERY, &mut t, &mut pct, 1, null_mut(), 0)
        } == 0
            || t != DEVPROP_TYPE_BYTE
        {
            continue;
        }

        let mut conn = -1i8;
        if unsafe {
            SetupDiGetDevicePropertyW(
                di,
                &dd,
                &IS_CONNECTED,
                &mut t,
                &mut conn as *mut _ as *mut u8,
                1,
                null_mut(),
                0,
            )
        } == 0
            || t != DEVPROP_TYPE_BOOLEAN
        {
            conn = -1; // DEVPROP_TRUE
        }

        let mut st = 0u32;
        let mut prob = 0u32;
        if unsafe { CM_Get_DevNode_Status(&mut st, &mut prob, dd.DevInst, 0) } == CR_SUCCESS
            && (st & DN_HAS_PROBLEM) != 0
        {
            continue;
        }
        if pct > 100 {
            continue;
        }
        if let Some(prev) = battery.get(&cid) {
            if prev.connected && conn == 0 {
                continue;
            }
        }
        battery.insert(
            cid,
            Found {
                pct: pct as i32,
                name: strip_service_suffix(name),
                connected: conn != 0,
            },
        );
    }

    for (cid, f) in battery {
        let is_conn = container_conn.get(&cid).copied().unwrap_or(f.connected);
        if !is_conn {
            continue;
        }
        let mut name = container_name
            .get(&cid)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or(f.name);
        if name.is_empty() {
            name = "Bluetooth device".to_string();
        }
        if ctx.out.iter().any(|o| o.name == name) {
            continue;
        }
        let mut kind = container_cod
            .get(&cid)
            .map(|&cod| kind_from_cod(cod))
            .unwrap_or(DeviceKind::Other);
        if kind == DeviceKind::Other {
            kind = guess_kind(&name);
        }
        ctx.out.push(DeviceStatus {
            key: format!("bt:{}", cid),
            name,
            via: "Bluetooth".to_string(),
            percent: f.pct,
            kind,
            ..Default::default()
        });
    }
}
